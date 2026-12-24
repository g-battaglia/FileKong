//! Network adapters for the `FileKong` engine. One session per concurrent operation.
mod dav;
mod ftp;
mod s3;
mod ssh;
mod transfer;
pub use transfer::{Transfer, local_list};

use filekong_core::{Entry, Error, Profile, Protocol, RemotePath, Result, checked_name};
use futures_util::TryStreamExt;
use object_store::{ObjectStoreExt, aws::AmazonS3};
use russh_sftp::client::SftpSession;
use std::time::Duration;
use suppaftp::tokio::AsyncRustlsFtpStream;
use tokio::io::{AsyncWriteExt, DuplexStream};

/// Keeps provider diagnostics bounded and strips control codes.
fn provider_error(error: impl std::fmt::Display) -> Error {
    Error::Provider(
        error
            .to_string()
            .chars()
            .filter(|c| !c.is_control())
            .take(300)
            .collect(),
    )
}

/// Private wire protocol handles.
enum Backend {
    /// Plain or protected FTP.
    Ftp(Box<AsyncRustlsFtpStream>),
    /// SSH subsystem.
    Sftp(SftpSession),
    /// HTTP authoring endpoint.
    Dav(dav::Dav),
    /// Bucket API.
    S3(Box<AmazonS3>),
}

/// A connected or authenticated client, not shared with the UI thread.
pub struct Session(Backend);

impl Session {
    /// Establishes a session without falling back to a less secure protocol.
    ///
    /// # Errors
    /// Returns a timeout, host verification error or provider error.
    pub async fn connect(profile: &Profile, password: &str) -> Result<Self> {
        profile.validate()?;
        tokio::time::timeout(Duration::from_secs(25), async {
            Ok(Self(match profile.protocol {
                Protocol::Ftp | Protocol::Explicit | Protocol::Implicit => {
                    Backend::Ftp(Box::new(ftp::connect(profile, password).await?))
                }
                Protocol::Sftp => Backend::Sftp(ssh::connect(profile, password).await?),
                Protocol::Davs | Protocol::Dav => Backend::Dav(dav::Dav::new(profile, password)?),
                Protocol::S3 => Backend::S3(Box::new(s3::connect(profile, password)?)),
            }))
        })
        .await
        .map_err(|_| Error::Invalid("Il server non risponde: verifica indirizzo e porta"))?
    }

    /// Lists validated direct children without following links.
    ///
    /// # Errors
    /// Fails on unsafe names, duplicate entries, timeout or protocol failure.
    pub async fn list(&mut self, path: &RemotePath) -> Result<Vec<Entry>> {
        let files = tokio::time::timeout(Duration::from_secs(60), async {
            match &mut self.0 {
                Backend::Ftp(f) => ftp::list(f, path).await,
                Backend::Sftp(f) => ssh::list(f, path.as_str()).await,
                Backend::Dav(f) => f.list(path).await,
                Backend::S3(f) => s3::list(f, path).await,
            }
        })
        .await
        .map_err(|_| Error::Invalid("Tempo esaurito durante l’elenco"))??;
        let mut names = std::collections::HashSet::new();
        for item in &files {
            if !names.insert(checked_name(&item.name)?) {
                return Err(Error::Invalid("Nomi duplicati nella directory"));
            }
        }
        Ok(files)
    }

    /// Creates one new directory, not its ancestors.
    ///
    /// # Errors
    /// Rejects virtual folders or returns a server error.
    pub async fn mkdir(&mut self, path: &RemotePath) -> Result<()> {
        checked_name(path.name())?;
        match &mut self.0 {
            Backend::Ftp(f) => f.mkdir(path.as_str()).await.map_err(provider_error),
            Backend::Sftp(f) => f.create_dir(path.as_str()).await.map_err(provider_error),
            Backend::Dav(f) => f.change("MKCOL", path, None).await,
            Backend::S3(_) => Err(Error::Invalid(
                "S3 crea un prefisso quando carichi il primo oggetto",
            )),
        }
    }

    /// Renames one resource; never attempts to rename the root.
    ///
    /// # Errors
    /// Returns conflicts, permissions or transport errors.
    pub async fn rename(&mut self, from: &RemotePath, to: &RemotePath) -> Result<()> {
        checked_name(from.name())?;
        checked_name(to.name())?;
        match &mut self.0 {
            Backend::Ftp(f) => f
                .rename(from.as_str(), to.as_str())
                .await
                .map_err(provider_error),
            Backend::Sftp(f) => f
                .rename(from.as_str(), to.as_str())
                .await
                .map_err(provider_error),
            Backend::Dav(f) => f.change("MOVE", from, Some(to)).await,
            Backend::S3(f) => f
                .rename_if_not_exists(&s3::key(from)?, &s3::key(to)?)
                .await
                .map_err(provider_error),
        }
    }

    /// Removes a single resource. Refuses recursive DAV collection deletes.
    ///
    /// # Errors
    /// Returns an error if the server refuses or cannot remove the resource safely.
    pub async fn remove(&mut self, path: &RemotePath, directory: bool) -> Result<()> {
        checked_name(path.name())?;
        let name = path.as_str();
        match &mut self.0 {
            Backend::Ftp(f) => if directory {
                f.rmdir(name).await
            } else {
                f.rm(name).await
            }
            .map_err(provider_error),
            Backend::Sftp(f) => if directory {
                f.remove_dir(name).await
            } else {
                f.remove_file(name).await
            }
            .map_err(provider_error),
            Backend::Dav(_) | Backend::S3(_) if directory => {
                Err(Error::Invalid("Eliminazione ricorsiva non consentita"))
            }
            Backend::Dav(f) => f.change("DELETE", path, None).await,
            Backend::S3(f) => f.delete(&s3::key(path)?).await.map_err(provider_error),
        }
    }

    /// Fetches a small file for an on-demand preview on a disposable connection.
    ///
    /// # Errors
    /// Rejects oversized bodies even if a server advertised a shorter length.
    pub async fn preview(&mut self, path: &RemotePath, limit: u32) -> Result<Vec<u8>> {
        use tokio::io::AsyncReadExt;
        let (input, out) = tokio::io::duplex(64 * 1024);
        let receive = async move {
            let mut bytes = Vec::new();
            input
                .take(u64::from(limit) + 1)
                .read_to_end(&mut bytes)
                .await?;
            if bytes.len() > limit as usize {
                return Err(Error::Invalid("File troppo grande per l’anteprima"));
            }
            Ok(bytes)
        };
        let (_, bytes) = tokio::try_join!(self.read(path, out), receive)?;
        Ok(bytes)
    }

    /// Reads the server stream and confirms protocol completion before returning.
    async fn read(&mut self, path: &RemotePath, mut out: DuplexStream) -> Result<()> {
        match &mut self.0 {
            Backend::Ftp(f) => {
                let mut data = f
                    .retr_as_stream(path.as_str())
                    .await
                    .map_err(provider_error)?;
                tokio::io::copy(&mut data, &mut out).await?;
                data.finish().await.map_err(provider_error)?;
            }
            Backend::Sftp(f) => {
                let mut file = f.open(path.as_str()).await.map_err(provider_error)?;
                tokio::io::copy(&mut file, &mut out).await?;
                file.close().await?;
            }
            Backend::Dav(f) => {
                let mut response = dav::Dav::send(f.request("GET", path)?).await?;
                while let Some(bytes) = response.chunk().await.map_err(provider_error)? {
                    out.write_all(&bytes).await?;
                }
            }
            Backend::S3(f) => {
                let mut stream = f
                    .get(&s3::key(path)?)
                    .await
                    .map_err(provider_error)?
                    .into_stream();
                while let Some(bytes) = stream.try_next().await.map_err(provider_error)? {
                    out.write_all(&bytes).await?;
                }
            }
        }
        Ok(())
    }

    /// Streams into a temporary object without buffering the whole file.
    async fn write(&mut self, path: &RemotePath, mut input: DuplexStream, size: u64) -> Result<()> {
        match &mut self.0 {
            Backend::Ftp(f) => {
                let mut data = f
                    .put_with_stream(path.as_str())
                    .await
                    .map_err(provider_error)?;
                tokio::io::copy(&mut input, &mut data).await?;
                data.finish().await.map_err(provider_error)?;
            }
            Backend::Sftp(f) => {
                let mut file = f.create(path.as_str()).await.map_err(provider_error)?;
                tokio::io::copy(&mut input, &mut file).await?;
                file.close().await?;
            }
            Backend::Dav(f) => {
                let stream = tokio_util::io::ReaderStream::new(input);
                dav::Dav::send(
                    f.request("PUT", path)?
                        .header("Content-Length", size)
                        .header("If-None-Match", "*")
                        .body(reqwest::Body::wrap_stream(stream)),
                )
                .await?;
            }
            Backend::S3(f) => s3::upload(f, path, input, size).await?,
        }
        Ok(())
    }
}
