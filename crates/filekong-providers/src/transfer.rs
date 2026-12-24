//! Staging and publication are separate steps: failed copies are never final files.
use super::{Backend, Session};
use filekong_core::{
    Control, Direction, Entry, Error, Job, Progress, RemotePath, Result, checked_name,
    collision_key, pump,
};
use std::{collections::HashSet, path::Path, time::Duration};
use tokio::{fs, io::duplex, sync::watch};

/// Lists local children without resolving symbolic links.
///
/// # Errors
/// Returns filesystem errors or rejects names which cannot safely round-trip.
pub async fn local_list(path: &Path) -> Result<Vec<Entry>> {
    let mut dir = fs::read_dir(path).await?;
    let mut entries = Vec::new();
    while let Some(item) = dir.next_entry().await? {
        let meta = item.metadata().await?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| Error::Invalid("Nome locale non UTF-8"))?;
        entries.push(Entry {
            name,
            directory: meta.is_dir(),
            link: meta.is_symlink() || (!meta.is_file() && !meta.is_dir()),
            size: meta.is_file().then_some(meta.len()),
            modified: meta.modified().ok(),
            mode: None,
        });
    }
    Ok(entries)
}

/// Controls for one job and all its descendants.
pub struct Transfer {
    /// Signals sent by the queue owner.
    pub control: watch::Receiver<Control>,
    /// Aggregate byte counter.
    pub progress: watch::Sender<Progress>,
    /// Maximum bytes per second; zero disables throttling.
    pub limit: u64,
    /// Explicit replace decision for a single regular local file only.
    pub replace_local: bool,
}
impl Transfer {
    /// Walks a directory iteratively to bound stack usage. Never follows links.
    ///
    /// # Errors
    /// Stops on conflicts, unsafe names, cancellation or a failed operation.
    pub async fn run(&self, session: &mut Session, job: Job) -> Result<()> {
        let mut pending = vec![(job.local, job.remote, job.directory, job.size)];
        while let Some((local, remote, directory, size)) = pending.pop() {
            if *self.control.borrow() == Control::Cancel {
                return Err(Error::Cancelled);
            }
            checked_name(remote.name())?;
            if !directory {
                match job.direction {
                    Direction::Upload => self.upload(session, &local, &remote, size).await?,
                    Direction::Download => {
                        self.download(
                            session,
                            &local,
                            &remote,
                            size,
                            self.replace_local && !job.directory,
                        )
                        .await?
                    }
                }
                continue;
            }
            let children = match job.direction {
                Direction::Upload => {
                    let meta = fs::symlink_metadata(&local).await?;
                    if !meta.is_dir() {
                        return Err(Error::Invalid("Cartella locale non valida"));
                    }
                    let children = local_list(&local).await?;
                    if !matches!(session.0, Backend::S3(_)) {
                        session.mkdir(&remote).await?;
                    }
                    children
                }
                Direction::Download => {
                    let children = session.list(&remote).await?;
                    // Only descend into directories this job created, not existing links.
                    fs::create_dir(&local).await?;
                    children
                }
            };
            let mut seen = HashSet::new();
            for child in children {
                if child.link {
                    continue;
                }
                if !seen.insert(collision_key(&child.name)) {
                    return Err(Error::Conflict(child.name));
                }
                pending.push((
                    local.join(&child.name),
                    remote.child(&child.name)?,
                    child.directory,
                    child.size,
                ));
            }
        }
        Ok(())
    }

    /// Writes to a private sibling and publishes only after protocol and disk completion.
    async fn download(
        &self,
        session: &mut Session,
        local: &Path,
        remote: &RemotePath,
        size: Option<u64>,
        replace: bool,
    ) -> Result<()> {
        let parent = local
            .parent()
            .ok_or(Error::Invalid("Destinazione non valida"))?;
        if let Ok(meta) = fs::symlink_metadata(local).await
            && (!replace || !meta.is_file())
        {
            return Err(Error::Conflict(local.display().to_string()));
        }
        let staging = tempfile::Builder::new()
            .prefix(".filekong-")
            .suffix(".part")
            .tempfile_in(parent)?;
        let mut output = fs::File::from_std(staging.reopen()?);
        let (input, writer) = duplex(128 * 1024);
        tokio::try_join!(
            session.read(remote, writer),
            pump(
                input,
                &mut output,
                size,
                self.control.clone(),
                &self.progress,
                self.limit
            )
        )?;
        output.sync_all().await?;
        drop(output);
        if *self.control.borrow() == Control::Cancel {
            return Err(Error::Cancelled);
        }
        if replace {
            staging.persist(local)
        } else {
            staging.persist_noclobber(local)
        }
        .map_err(|e| e.error)?;
        Ok(())
    }

    /// Uses a random staging name and confirms the destination is still free.
    async fn upload(
        &self,
        session: &mut Session,
        local: &Path,
        remote: &RemotePath,
        size: Option<u64>,
    ) -> Result<()> {
        let meta = fs::symlink_metadata(local).await?;
        if !meta.is_file() || size.is_some_and(|size| size != meta.len()) {
            return Err(Error::Invalid("Sorgente cambiata o non regolare"));
        }
        let input = fs::File::open(local).await?;
        let parent = remote.parent();
        let occupied = |rows: &[Entry]| {
            rows.iter()
                .any(|entry| collision_key(&entry.name) == collision_key(remote.name()))
        };
        if occupied(&session.list(&parent).await?) {
            return Err(Error::Conflict(remote.name().into()));
        }
        let temp = parent.child(&format!("filekong-{}.part", uuid::Uuid::new_v4()))?;
        let (reader, output) = duplex(128 * 1024);
        let result = async {
            tokio::try_join!(
                session.write(&temp, reader, meta.len()),
                pump(
                    input,
                    output,
                    Some(meta.len()),
                    self.control.clone(),
                    &self.progress,
                    self.limit
                )
            )?;
            let rows = session.list(&parent).await?;
            if occupied(&rows) {
                return Err(Error::Conflict(remote.name().into()));
            }
            let staged = rows
                .iter()
                .find(|e| e.name == temp.name())
                .ok_or(Error::Invalid("File temporaneo remoto assente"))?;
            if staged.size.is_some_and(|n| n != meta.len()) {
                return Err(Error::Invalid("Dimensione remota errata"));
            }
            if *self.control.borrow() == Control::Cancel {
                return Err(Error::Cancelled);
            }
            session.rename(&temp, remote).await
        }
        .await;
        if result.is_err() {
            let _ =
                tokio::time::timeout(Duration::from_secs(5), session.remove(&temp, false)).await;
        }
        result
    }
}
