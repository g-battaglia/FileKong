//! `FileKong` domain types. No network library or windowing dependencies.

mod compare;
mod path;
mod transfer;
pub use compare::{Comparison, compare};

pub use path::{RemotePath, checked_name, collision_key};
use serde::{Deserialize, Serialize};
use std::{fmt, path::PathBuf, time::SystemTime};
pub use transfer::{Control, Direction, Job, Progress, pump};

/// Operations fail closed instead of changing protocol or skipping an entry.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Invalid input, or a server response that cannot safely be interpreted.
    #[error("{0}")]
    Invalid(&'static str),
    /// Local file or stream error.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Provider failure with a sanitized diagnostic.
    #[error("{0}")]
    Provider(String),
    /// SSH host not previously trusted, before any authentication attempt.
    #[error("Verifica l’impronta SSH: {0}")]
    Fingerprint(String),
    /// Destination exists and no replace policy was supplied.
    #[error("Esiste già: {0}")]
    Conflict(String),
    /// User cancelled the operation.
    #[error("Annullato")]
    Cancelled,
}

/// Shared result type for the engine.
pub type Result<T> = std::result::Result<T, Error>;

/// The configured transport. Never infer encryption from the port alone.
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Protocol {
    /// FTP with AUTH TLS.
    #[default]
    Explicit,
    /// TLS handshake before the FTP banner.
    Implicit,
    /// Unencrypted FTP.
    Ftp,
    /// SSH file transfer subsystem.
    Sftp,
    /// `WebDAV` over TLS.
    Davs,
    /// Unencrypted `WebDAV`.
    Dav,
    /// S3-compatible service over HTTPS.
    S3,
}

impl Protocol {
    /// Default service port, editable by the user.
    pub fn port(self) -> u16 {
        match self {
            Self::Explicit | Self::Ftp => 21,
            Self::Implicit => 990,
            Self::Sftp => 22,
            Self::Davs | Self::S3 => 443,
            Self::Dav => 80,
        }
    }

    /// Whether credentials and contents are sent in clear text.
    pub fn insecure(self) -> bool {
        matches!(self, Self::Ftp | Self::Dav)
    }
}

impl fmt::Display for Protocol {
    /// Displays an unambiguous connection mode.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Explicit => "FTPS esplicito",
            Self::Implicit => "FTPS implicito",
            Self::Ftp => "FTP · non cifrato",
            Self::Sftp => "SFTP",
            Self::Davs => "WebDAV HTTPS",
            Self::Dav => "WebDAV · non cifrato",
            Self::S3 => "S3 compatibile",
        })
    }
}

/// Persistable settings. There is deliberately no field for a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Endpoint host without URL syntax.
    pub host: String,
    /// Explicit destination port.
    pub port: u16,
    /// Chosen transport.
    pub protocol: Protocol,
    /// Login name or access key identifier.
    pub user: String,
    /// Initial folder, independent of the credentials.
    pub folder: RemotePath,
    /// Optional private key file, never the key contents.
    pub key: Option<PathBuf>,
    /// Optional additional CA file for FTPS.
    pub ca: Option<PathBuf>,
    /// Previously confirmed SSH fingerprint.
    pub fingerprint: Option<String>,
    /// FTP active mode instead of passive.
    pub active: bool,
    /// S3 bucket name.
    pub bucket: String,
    /// S3 signing region.
    pub region: String,
}

impl Default for Profile {
    /// Starts with encryption required.
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 21,
            protocol: Protocol::Explicit,
            user: String::new(),
            folder: RemotePath::default(),
            key: None,
            ca: None,
            fingerprint: None,
            active: false,
            bucket: String::new(),
            region: "us-east-1".into(),
        }
    }
}

impl Profile {
    /// Parses a pasted address without retaining URL secrets or query parameters.
    ///
    /// # Errors
    /// Rejects ambiguous authorities, unknown schemes, credentials and invalid paths.
    pub fn address(&mut self, input: &str) -> Result<()> {
        use Protocol::*;
        let invalid = Error::Invalid("Indirizzo non valido. Inserisci la password separatamente.");
        let (scheme, rest) = input.trim().split_once("://").unwrap_or(("", input.trim()));
        let protocol = match scheme.to_ascii_lowercase().as_str() {
            "" => self.protocol,
            "ftp" => Ftp,
            "ftps" | "ftpes" => Explicit,
            "ftpsi" => Implicit,
            "sftp" => Sftp,
            "https" | "davs" | "webdavs" => Davs,
            "http" | "dav" | "webdav" => Dav,
            "s3" => S3,
            _ => return Err(Error::Invalid("Protocollo non supportato")),
        };
        if rest.chars().any(char::is_control) || rest.contains(['?', '#', '\\']) {
            return Err(invalid);
        }
        // A custom scheme preserves explicit ports, including 80 and 443.
        let url = url::Url::parse(&format!("filekong://{rest}"))
            .map_err(|_| Error::Invalid("Controlla server e porta"))?;
        if url.password().is_some() {
            return Err(invalid);
        }
        let host = url.host_str().ok_or(invalid)?.trim_matches(['[', ']']);
        let port = url.port().unwrap_or(if scheme.is_empty() {
            self.port
        } else {
            protocol.port()
        });
        if self.host != host || self.port != port || self.protocol != protocol {
            self.fingerprint = None;
        }
        self.host = host.into();
        self.port = port;
        self.protocol = protocol;
        if !url.username().is_empty() {
            self.user = url.username().into();
        }
        if !url.path().is_empty() {
            self.folder = RemotePath::try_from(url.path().to_string())?;
        }
        self.validate()
    }

    /// Checks even deserialized profiles before making any network request.
    ///
    /// # Errors
    /// Rejects invalid endpoint and command delimiters.
    pub fn validate(&self) -> Result<()> {
        if self.port == 0
            || self.host.is_empty()
            || self
                .host
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
            || self
                .host
                .contains(['/', '@', '?', '#', '%', '\\', '[', ']'])
            || (self.host.contains(':') && self.host.parse::<std::net::Ipv6Addr>().is_err())
            || self.user.chars().any(char::is_control)
        {
            return Err(Error::Invalid("Controlla server, utente e porta"));
        }
        Ok(())
    }

    /// Identifies a credential independently of the initial directory.
    pub fn id(&self) -> String {
        format!(
            "{:?}://{}@{}:{}/{}",
            self.protocol, self.user, self.host, self.port, self.bucket
        )
    }
}

/// Minimal listing metadata; a missing size is distinct from zero bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// A single component, not a path.
    pub name: String,
    /// Whether the entry is a directory.
    pub directory: bool,
    /// Symlinks must not be recursively followed.
    pub link: bool,
    /// Regular file length in bytes if available.
    pub size: Option<u64>,
    /// Last modification time if available.
    pub modified: Option<SystemTime>,
    /// Unix mode bits, if available.
    pub mode: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    /// Plain FTP is never inferred from an unqualified address.
    fn addresses() -> Result<()> {
        let mut profile = Profile::default();
        profile.address("files.example")?;
        assert_eq!(profile.protocol, Protocol::Explicit);
        profile.address("sftp://anna@[::1]:2222/foto")?;
        assert_eq!(
            (profile.port, profile.host.as_str(), profile.user.as_str()),
            (2222, "::1", "anna")
        );
        assert_eq!(profile.folder.as_str(), "/foto");
        assert!(profile.address("ftp://me:secret@example.org").is_err());
        assert!(profile.address("https://example.org/?token=abc").is_err());
        Ok(())
    }
}
