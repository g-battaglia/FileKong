//! Bind destructive operations to the pane, endpoint and files the user reviewed.
use super::*;
use filekong_core::checked_name;
use std::collections::HashMap;

/// Immutable selection snapshot. A refresh or tab change cannot retarget a deletion.
pub(crate) struct Removal {
    /// Original tab for remote operations.
    tab: u64,
    /// Server identity shown to the user, never parsed for connection details.
    pub host: String,
    /// Exact directory at the time of the request.
    pub folder: String,
    /// Selected entries in visual order, never array indices into a later listing.
    pub entries: Vec<Entry>,
}

impl Removal {
    /// Requires every reviewed entry to match the latest available metadata.
    fn validate(&self, current: &[Entry]) -> Result<(), Error> {
        let by_name: HashMap<_, _> = current.iter().map(|e| (e.name.as_str(), e)).collect();
        for item in &self.entries {
            checked_name(&item.name)?;
            if by_name.get(item.name.as_str()).copied() != Some(item) {
                return Err(Error::Invalid(
                    "La selezione è cambiata. Aggiorna la cartella e riprova.",
                ));
            }
        }
        Ok(())
    }

    /// Re-list before the first mutation. Stop on the first failure; do not retry.
    async fn execute(&self, side: Side, access: Access) -> Result<(), Error> {
        if side == Side::Local {
            let folder = PathBuf::from(&self.folder);
            if !folder.is_absolute() {
                return Err(Error::Invalid("Percorso locale non valido"));
            }
            self.validate(&local_list(&folder).await?)?;
            for (done, item) in self.entries.iter().enumerate() {
                let path = folder.join(&item.name);
                tokio::task::spawn_blocking(move || trash(path))
                    .await
                    .map_err(|_| Error::Invalid("Cestino non disponibile"))?
                    .map_err(|e| self.failure(done, e))?;
            }
        } else {
            let folder = RemotePath::try_from(self.folder.clone())?;
            let mut session = Session::connect(&access.profile, &access.secret).await?;
            self.validate(&session.list(&folder).await?)?;
            for (done, item) in self.entries.iter().enumerate() {
                let target = folder.child(&item.name)?;
                // Never traverse directories or dereference a symbolic link.
                session
                    .remove(&target, item.directory && !item.link)
                    .await
                    .map_err(|e| self.failure(done, e))?;
            }
        }
        Ok(())
    }

    /// Report prior successes even if the server refused a later item.
    fn failure(&self, done: usize, error: Error) -> Error {
        Error::Provider(format!(
            "{done} di {} rimossi. {}: {error}",
            self.entries.len(),
            self.entries[done].name
        ))
    }
}

/// Uses Finder's trash facility. No permanent delete fallback on unsupported volumes.
#[cfg(target_os = "macos")]
fn trash(path: PathBuf) -> Result<(), Error> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = NSURL::from_file_path(path).ok_or(Error::Invalid("Percorso locale non valido"))?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|_| Error::Invalid("Impossibile spostare nel Cestino"))
}

/// GIO honors the desktop's trash policy and never invokes a shell.
#[cfg(not(target_os = "macos"))]
fn trash(path: PathBuf) -> Result<(), Error> {
    let status = std::process::Command::new("gio")
        .args(["trash", "--"])
        .arg(path)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Invalid("Cestino non disponibile"))
    }
}

impl App {
    /// Opens the confirmation page without initiating any file operation.
    pub(super) fn request_removal(&mut self, side: Side) -> Task<Message> {
        let (Some(tab), Some(pane)) = (self.tabs.get(self.active), self.pane(side)) else {
            return Task::none();
        };
        if pane.busy || pane.selected.is_empty() {
            return self.warn("Attendi il caricamento e seleziona almeno un file");
        }
        // Never ask for approval of undisclosed targets or render an unbounded dialog.
        if pane.selected.len() > 100 {
            return self.warn("Per sicurezza, seleziona al massimo 100 elementi per volta.");
        }
        let entries: Vec<_> = pane
            .rows
            .iter()
            .filter(|i| pane.selected.contains(i))
            .filter_map(|i| pane.entries.get(*i).cloned())
            .collect();
        if entries.len() != pane.selected.len() {
            return self.warn("Selezione non più disponibile");
        }
        if side == Side::Remote
            && matches!(
                tab.access.profile.protocol,
                Protocol::Dav | Protocol::Davs | Protocol::S3
            )
            && entries.iter().any(|item| item.directory)
        {
            return self.warn("Per questo server puoi eliminare solo file, non intere cartelle.");
        }
        self.removal = Some(Removal {
            tab: tab.id,
            host: format!("{}:{}", tab.access.profile.host, tab.access.profile.port),
            folder: pane.path.clone(),
            entries,
        });
        self.page = Page::Action(Action::Delete(side));
        Task::none()
    }

    /// Consume the pending request once, so a second click cannot repeat it.
    pub(super) fn confirm_removal(&mut self, side: Side) -> Task<Message> {
        let Some(targets) = self.removal.take() else {
            return Task::none();
        };
        self.page = Page::Files;
        let Some(tab) = self.tabs.get(self.active).filter(|t| t.id == targets.tab) else {
            return self.warn("Sessione cambiata: operazione annullata");
        };
        if self
            .pane(side)
            .is_none_or(|pane| pane.path != targets.folder)
        {
            return self.warn("Cartella cambiata: operazione annullata");
        }
        let access = tab.access.clone();
        let id = tab.id;
        let folder = targets.folder.clone();
        Task::perform(
            async move {
                targets
                    .execute(side, access)
                    .await
                    .map_err(|e| e.to_string())
            },
            move |result| Message::Removed(side, id, folder.clone(), result),
        )
    }

    /// Refresh the original folder even on partial failure, without overriding navigation.
    pub(super) fn removed(
        &mut self,
        side: Side,
        id: u64,
        folder: String,
        result: Result<(), String>,
    ) -> Task<Message> {
        if let Err(error) = result {
            self.notice = Some(error);
        }
        let active = self.active;
        if side == Side::Remote {
            let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
                return Task::none();
            };
            self.active = index;
        }
        let task = if self.pane(side).is_some_and(|p| p.path == folder && !p.busy) {
            self.reload(side)
        } else {
            Task::none()
        };
        self.active = active;
        task
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Creates an offline browser without executing the storage-loading task.
    fn browser_with(entries: Vec<Entry>, access: Access) -> App {
        let (mut app, _) = App::boot();
        app.store = None;
        app.loading = false;
        app.page = Page::Files;
        let pane = Pane {
            path: "/review".into(),
            rows: Arc::new((0..entries.len()).collect()),
            entries: Arc::new(entries),
            ..Default::default()
        };
        app.tabs.push(Tab {
            id: 7,
            access,
            pane,
        });
        app
    }

    /// Right-click preserves a selected group, but replaces it for an unrelated row.
    #[test]
    fn context_selection_and_cancel() {
        let access = Access {
            profile: Profile::default(),
            secret: "".into(),
            browser: Arc::default(),
        };
        let files = ["a", "b", "c"].map(|name| Entry {
            name: name.into(),
            ..Default::default()
        });
        let mut app = browser_with(files.to_vec(), access);
        let side = Side::Remote;
        app.tabs[0].pane.select(0, false, false);
        app.tabs[0].pane.select(1, true, false);
        let _ = app.update(Message::Context(side, 1));
        assert!(app.menu.is_some());
        assert_eq!(app.tabs[0].pane.selected.len(), 2);
        let _ = app.update(Message::Action(Action::Delete(side)));
        assert!(app.menu.is_none());
        assert_eq!(app.removal.as_ref().unwrap().entries, files[..2]);
        let _ = app.update(Message::Back);
        assert!(app.removal.is_none() && app.page == Page::Files);
        let _ = app.update(Message::Context(side, 2));
        assert_eq!(app.tabs[0].pane.one(), Some(&files[2]));
        let _ = app.update(Message::CloseMenu);
        assert!(app.menu.is_none() && app.page == Page::Files);
    }

    /// Review two real SFTP files, then change selection before executing the snapshot.
    #[tokio::test]
    #[ignore = "run with uv run tests/servers.py"]
    async fn sftp_reviewed_batch() -> Result<(), Error> {
        let mut profile = Profile {
            protocol: Protocol::Sftp,
            host: "127.0.0.1".into(),
            user: "tester".into(),
            port: std::env::var("FILEKONG_SFTP")
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or(Error::Invalid("Server non avviato"))?,
            ..Default::default()
        };
        let Err(Error::Fingerprint(pin)) = Session::connect(&profile, "fixture").await else {
            return Err(Error::Invalid("Impronta SSH non richiesta"));
        };
        profile.fingerprint = Some(pin);
        let access = Access {
            profile,
            secret: "fixture".into(),
            browser: Arc::default(),
        };
        let folder = RemotePath::default().child("review")?;
        let mut files = access.list(&folder).await?;
        files.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            files.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["a.txt", "b.txt", "keep.txt"]
        );
        let mut app = browser_with(files, access.clone());
        let side = Side::Remote;
        app.tabs[0].pane.select(0, false, false);
        app.tabs[0].pane.select(1, true, false);
        let _ = app.update(Message::Context(side, 0));
        let _ = app.update(Message::Action(Action::Delete(side)));
        assert_eq!(access.list(&folder).await?.len(), 3);
        app.tabs[0].pane.select(2, false, false);
        let targets = app.removal.take().unwrap();
        targets.execute(side, access.clone()).await?;
        let remaining = access.list(&folder).await?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "keep.txt");
        Ok(())
    }

    #[test]
    /// A changed or missing file invalidates the entire batch before any deletion.
    fn detect_stale_selection() {
        let file = Entry {
            name: "one.txt".into(),
            size: Some(15),
            ..Default::default()
        };
        let mut snapshot = Removal {
            tab: 1,
            host: String::new(),
            folder: "/".into(),
            entries: vec![file.clone()],
        };
        assert!(snapshot.validate(std::slice::from_ref(&file)).is_ok());
        assert!(snapshot.validate(&[]).is_err());
        snapshot.entries[0].size = Some(16);
        assert!(snapshot.validate(&[file]).is_err());
    }
}
