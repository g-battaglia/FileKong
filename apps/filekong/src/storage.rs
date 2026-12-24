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
    /// Ordered recent endpoint IDs; `None` denotes a pre-history snapshot.
    recent: Option<Vec<String>>,
    /// Pinned endpoints are independent of both recency and folder bookmarks.
    pinned: Vec<String>,
    /// Last successful connection time in Unix seconds, absent for legacy profiles.
    last_used: std::collections::BTreeMap<String, i64>,
    /// User-pinned folders.
    pub bookmarks: Vec<Bookmark>,
    /// Unfinished work without replace authorization.
    pub pending: Vec<Job>,
}

/// Sidebar grouping. Every endpoint appears in exactly one group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// Explicitly pinned server, independent of connection history.
    Pinned,
    /// Recently authenticated server.
    Recent,
    /// Older sessions, or profiles left after clearing the recent list.
    Saved,
}

impl Library {
    /// Display the last eight distinct successes, keeping older profiles available.
    const RECENT_LIMIT: usize = 8;

    /// Older snapshots already stored profiles in reverse connection order.
    fn migrate_history(&mut self) {
        if self.recent.is_none() {
            self.recent = Some(
                self.profiles
                    .iter()
                    .take(Self::RECENT_LIMIT)
                    .map(Profile::id)
                    .collect(),
            );
        }
    }

    /// Updates a profile in place; only successful listings should advance recency.
    pub fn connected(&mut self, profile: Profile, now: i64) {
        self.migrate_history();
        let id = profile.id();
        self.profiles.retain(|p| p.id() != id);
        self.profiles.insert(0, profile);
        let recent = self.recent.get_or_insert_default();
        recent.retain(|other| other != &id);
        recent.insert(0, id.clone());
        recent.truncate(Self::RECENT_LIMIT);
        self.last_used.insert(id, now);
    }

    /// Chooses the highest priority group without duplicating rows.
    pub fn group(&self, profile: &Profile) -> Group {
        let id = profile.id();
        if self.pinned.contains(&id) {
            Group::Pinned
        } else if self.recent.as_ref().is_some_and(|ids| ids.contains(&id)) {
            Group::Recent
        } else {
            Group::Saved
        }
    }

    /// Formats only known timestamps; legacy records are not assigned a fake date.
    pub fn last_connection(&self, profile: &Profile) -> Option<String> {
        let then = chrono::DateTime::from_timestamp(*self.last_used.get(&profile.id())?, 0)?
            .with_timezone(&chrono::Local);
        let today = chrono::Local::now().date_naive();
        let format = match (today - then.date_naive()).num_days() {
            0 => "Oggi alle %H:%M",
            1 => "Ieri alle %H:%M",
            _ => "%d/%m/%Y alle %H:%M",
        };
        Some(then.format(format).to_string())
    }

    /// Saves an endpoint without sending credentials or changing the list of recent logins.
    pub fn toggle_pin(&mut self, profile: Profile) {
        self.migrate_history();
        let id = profile.id();
        if let Some(index) = self.pinned.iter().position(|key| *key == id) {
            self.pinned.remove(index);
        } else {
            self.pinned.push(id.clone());
            if !self.profiles.iter().any(|p| p.id() == id) {
                self.profiles.push(profile);
            }
        }
    }

    /// Clearing history must not forget SSH trust decisions or saved profiles.
    pub fn clear_history(&mut self) {
        self.recent = Some(Vec::new());
        self.last_used.clear();
        self.profiles.sort_by_cached_key(|p| p.host.to_lowercase());
    }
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
    /// The directory outline replaces the old, independently hidden connections list.
    #[serde(rename = "folder_tree")]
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
            sidebar: true,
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
        let mut library: Library = toml::from_str(saved.as_deref().unwrap_or_default())?;
        library.migrate_history();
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
    /// Successful connections survive restart, move to the top and retain their own trust pins.
    fn history_and_favorites() -> StorageResult<()> {
        let temp = tempfile::tempdir()?;
        let store = Store {
            root: temp.path().into(),
            written: Arc::default(),
        };
        let mut library = Library::default();
        let first = Profile {
            host: "nas.local".into(),
            user: "one".into(),
            fingerprint: Some("verified".into()),
            ..Default::default()
        };
        let second = Profile {
            user: "two".into(),
            ..first.clone()
        };
        library.connected(first.clone(), 1);
        library.connected(second.clone(), 2);
        library.connected(first.clone(), 3);
        library.toggle_pin(second.clone());
        store.save(1, &library, &Settings::default())?;
        let mut loaded = store.load()?.0;
        assert_eq!(loaded.profiles, [first.clone(), second.clone()]);
        assert_eq!(loaded.group(&first), Group::Recent);
        assert_eq!(loaded.group(&second), Group::Pinned);
        loaded.clear_history();
        store.save(2, &loaded, &Settings::default())?;
        let cleared = store.load()?.0;
        assert_eq!(cleared.group(&first), Group::Saved);
        assert_eq!(cleared.group(&second), Group::Pinned);
        assert!(cleared.last_connection(&first).is_none());
        assert_eq!(cleared.profiles[0].fingerprint, first.fingerprint);
        Ok(())
    }

    #[test]
    /// An old installation restores its recent servers even before a new login.
    fn legacy_profiles() -> StorageResult<()> {
        let mut library: Library = toml::from_str("[[profiles]]\nhost='existing.local'\n")?;
        library.migrate_history();
        assert_eq!(library.group(&library.profiles[0]), Group::Recent);
        Ok(())
    }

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
        library.connected(p, 12345);
        store.save(2, &library, &Settings::default())?;
        store.save(1, &Library::default(), &Settings::default())?;
        assert_eq!(store.load()?.0, library);
        Ok(())
    }
}
