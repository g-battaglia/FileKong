//! Local state. No secret can be serialized in a snapshot.
use directories::ProjectDirs;
use filekong_core::{Job, Profile, RemotePath};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// One folder pinned to a specific server, not the currently active tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Bookmark {
    /// Endpoint identifier.
    pub server: String,
    /// Absolute initial directory.
    pub path: RemotePath,
}

/// Recoverable intents only: restored jobs require explicit user action.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Library {
    /// Successfully connected endpoints.
    pub profiles: Vec<Profile>,
    /// User-pinned folders.
    pub bookmarks: Vec<Bookmark>,
    /// Unfinished work without replace authorization.
    pub pending: Vec<Job>,
}

/// Which optional panel is currently visible.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Panel {
    /// One remote list.
    #[default]
    Single,
    /// Local and remote side by side.
    Split,
    /// A read-only metadata inspector.
    Info,
}

/// User appearance preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Appearance {
    /// Follow the desktop.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// A versioned, resettable set of visual choices, separate from credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    /// File format version.
    version: u8,
    /// Color scheme.
    pub theme: Appearance,
    /// Optional side panel.
    pub panel: Panel,
    /// Show saved servers.
    pub sidebar: bool,
    /// Show dot files.
    pub hidden: bool,
    /// Use 28 rather than 36 logical pixels.
    pub compact: bool,
    /// Show the modification column.
    pub dates: bool,
    /// Show the file size column.
    pub sizes: bool,
    /// Expand the queue to show every task.
    pub queue: bool,
    /// Relative width of the local pane.
    pub split: u16,
    /// Parallel operations per endpoint.
    pub parallel: usize,
    /// Per-job bandwidth in KiB/s; zero means unlimited.
    pub bandwidth: u32,
}
impl Default for Settings {
    /// A quiet one-pane browser with no initial activity.
    fn default() -> Self {
        Self {
            version: 1,
            theme: Appearance::System,
            panel: Panel::Single,
            sidebar: false,
            hidden: false,
            compact: false,
            dates: true,
            sizes: true,
            queue: false,
            split: 50,
            parallel: 2,
            bandwidth: 0,
        }
    }
}

/// Serialized writers with monotonically ordered snapshots. A slower old task
/// cannot overwrite a newer save even if the runtime schedules it last.
#[derive(Clone)]
pub(crate) struct Store {
    /// Application-private directory.
    root: PathBuf,
    /// Last committed revision for this process.
    written: Arc<Mutex<u64>>,
}
/// Storage failures are rendered as actionable diagnostics, not panics.
type StorageResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
impl Store {
    /// Resolves platform conventions without creating files on first launch.
    pub fn open() -> Option<Self> {
        ProjectDirs::from("org", "FileKong", "FileKong").map(|p| Self {
            root: p.data_local_dir().into(),
            written: Arc::default(),
        })
    }

    /// Creates the schema once. Future migrations can preserve the previous row.
    fn db(&self) -> StorageResult<Connection> {
        fs::create_dir_all(&self.root)?;
        let db = Connection::open(self.root.join("filekong.sqlite3"))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS library (id INTEGER PRIMARY KEY CHECK(id=1), snapshot TEXT NOT NULL);")?;
        Ok(db)
    }

    /// Loads both documents, preserving malformed files for manual recovery.
    pub fn load(&self) -> StorageResult<(Library, Settings)> {
        use rusqlite::OptionalExtension;
        let saved: Option<String> = self
            .db()?
            .query_row("SELECT snapshot FROM library WHERE id=1", [], |r| r.get(0))
            .optional()?;
        let library = toml::from_str(saved.as_deref().unwrap_or_default())?;
        let mut settings: Settings = match fs::read_to_string(self.root.join("view.toml")) {
            Ok(data) => toml::from_str(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e.into()),
        };
        if settings.version != 1 {
            return Err("Versione delle preferenze non supportata".into());
        }
        settings.split = settings.split.clamp(25, 75);
        settings.parallel = settings.parallel.clamp(1, 8);
        Ok((library, settings))
    }

    /// Atomically replaces each document. Call only from a blocking worker.
    pub fn save(&self, revision: u64, library: &Library, settings: &Settings) -> StorageResult<()> {
        let mut written = self.written.lock().map_err(|_| "Archivio bloccato")?;
        if revision <= *written {
            return Ok(());
        }
        let db = self.db()?;
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        file.write_all(toml::to_string(settings)?.as_bytes())?;
        file.as_file().sync_all()?;
        db.execute(
            "INSERT OR REPLACE INTO library(id, snapshot) VALUES(1, ?1)",
            [toml::to_string(library)?],
        )?;
        *written = revision;
        file.persist(self.root.join("view.toml"))?;
        Ok(())
    }
}

/// Reads a credential only in response to a user selecting that profile.
pub(crate) fn password(id: &str) -> Option<String> {
    keyring::Entry::new("org.filekong.desktop", id)
        .ok()?
        .get_password()
        .ok()
}

/// Saves a secret only after successful login and an explicit request.
pub(crate) fn remember(id: &str, secret: &str) -> Result<(), String> {
    keyring::Entry::new("org.filekong.desktop", id)
        .and_then(|entry| entry.set_password(secret))
        .map_err(|_| "Portachiavi non disponibile: password solo in memoria".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    /// Resetting the view or receiving a delayed save cannot erase the library.
    fn recovery() -> StorageResult<()> {
        let temp = tempfile::tempdir()?;
        let store = Store {
            root: temp.path().into(),
            written: Arc::default(),
        };
        let mut library = Library::default();
        let p = Profile {
            host: "server.example".into(),
            ..Default::default()
        };
        library.pending.push(Job {
            profile: p.id(),
            direction: filekong_core::Direction::Download,
            local: temp.path().join("x"),
            remote: RemotePath::default().child("x")?,
            directory: false,
            size: Some(0),
        });
        library.profiles.push(p);
        store.save(2, &library, &Settings::default())?;
        store.save(1, &Library::default(), &Settings::default())?;
        assert_eq!(store.load()?.0, library);
        Ok(())
    }
}
