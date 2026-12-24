//! Desktop queue policy. Only explicit user actions restart recovered work.
use filekong_core::{Control, Job, Profile, Progress};
use std::sync::Arc;
use tokio::sync::watch;

/// Not serializable or printable, so messages and snapshots cannot leak passwords.
#[derive(Clone)]
pub(crate) struct Access {
    /// Endpoint and authentication mode.
    pub profile: Profile,
    /// In-memory secret supplied by the user or their system keyring.
    pub secret: Arc<str>,
    /// Only directory reads share this channel. Transfers own independent clients.
    pub browser: Arc<tokio::sync::Mutex<Option<filekong_providers::Session>>>,
}

impl Access {
    /// Reuses the control connection but discards it on any failed or cancelled listing.
    pub async fn list(
        &self,
        path: &filekong_core::RemotePath,
    ) -> filekong_core::Result<Vec<filekong_core::Entry>> {
        let mut slot = self.browser.lock().await;
        let mut session = if let Some(session) = slot.take() {
            session
        } else {
            filekong_providers::Session::connect(&self.profile, &self.secret).await?
        };
        let rows = session.list(path).await?;
        *slot = Some(session);
        Ok(rows)
    }
}
/// A transfer can be retried only after its previous worker has stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    /// Awaiting per-server capacity.
    Ready,
    /// Active, including a paused worker with a live socket.
    Working,
    /// Restored from disk, never auto-started.
    Restored,
    /// Conflict requiring a choice.
    Conflict,
    /// Failed with a visible diagnostic.
    Failed(String),
    /// Transfer and final rename both succeeded.
    Done,
    /// Explicitly skipped or cancelled.
    Cancelled,
}
/// A single row with bounded channels, avoiding progress event backlogs.
pub(crate) struct Item {
    /// Identity remains stable when other rows are dismissed.
    pub id: u64,
    /// Persistent copy intent.
    pub job: Job,
    /// Live status.
    pub state: State,
    /// Ephemeral replace permission.
    pub replace: bool,
    /// UI to engine signal.
    pub control: watch::Sender<Control>,
    /// Engine to UI sample.
    pub progress: watch::Receiver<Progress>,
}
impl Item {
    /// Creates a fresh or suspended job without spawning a worker.
    pub fn new(id: u64, job: Job, state: State) -> Self {
        Self {
            id,
            job,
            state,
            replace: false,
            control: watch::channel(Control::Running).0,
            progress: watch::channel(Progress::default()).1,
        }
    }
    /// Only successful or intentionally discarded jobs leave persistent storage.
    pub fn pending(&self) -> bool {
        !matches!(self.state, State::Done | State::Cancelled)
    }
}

/// Picks one eligible job, preventing competing writes to a single destination.
pub(crate) fn next(items: &[Item], max: usize) -> Option<usize> {
    items.iter().position(|item| {
        if item.state != State::Ready {
            return false;
        }
        let mut running = 0;
        for other in items.iter().filter(|other| other.state == State::Working) {
            if item.job.local == other.job.local {
                return false;
            }
            if item.job.profile == other.job.profile {
                if item.job.remote == other.job.remote {
                    return false;
                }
                running += 1;
            }
        }
        running < max
    })
}
