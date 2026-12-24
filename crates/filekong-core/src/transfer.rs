//! Bounded streaming, independent of both protocol and renderer.
use crate::{Error, RemotePath, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::watch,
};

/// Transfer orientation relative to the local filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    /// Local to server.
    Upload,
    /// Server to local.
    Download,
}

/// A recoverable intent without credentials or overwrite authorization.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    /// Saved endpoint identifier.
    pub profile: String,
    /// Direction of the copy.
    pub direction: Direction,
    /// Full local path.
    pub local: PathBuf,
    /// Full remote path.
    pub remote: RemotePath,
    /// Whether to walk a directory tree.
    pub directory: bool,
    /// Expected bytes for a single file, when known.
    pub size: Option<u64>,
}

/// Control signals are observed even while the network is stalled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Control {
    /// Copy the next chunk.
    #[default]
    Running,
    /// Hold the current transfer open without reading more data.
    Paused,
    /// Drop the data streams, never publish the temporary file.
    Cancel,
}

/// Small coalesced UI snapshot, never actual file contents.
#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
    /// Bytes copied, including completed files in this job.
    pub bytes: u64,
    /// Average bytes per second of active copying.
    pub speed: u64,
}

/// Copies with bounded backpressure and at most ten intermediate updates per second.
/// The provider must still confirm final protocol status after this returns.
///
/// # Errors
/// Returns stream errors, cancellation, or a length mismatch.
pub async fn pump(
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
    expected: Option<u64>,
    mut control: watch::Receiver<Control>,
    progress: &watch::Sender<Progress>,
    limit: u64,
) -> Result<u64> {
    let mut buf = vec![0; 128 * 1024];
    let mut bytes = 0;
    let base = progress.borrow().bytes;
    let mut start = Instant::now();
    let mut last = start;
    loop {
        let signal = *control.borrow_and_update();
        match signal {
            Control::Cancel => return Err(Error::Cancelled),
            Control::Paused => {
                let paused = Instant::now();
                control.changed().await.map_err(|_| Error::Cancelled)?;
                start += paused.elapsed();
                continue;
            }
            Control::Running => {}
        }
        // read and write are cancellation-safe; never restart a partial write_all.
        let n = tokio::select! {
            result = input.read(&mut buf) => result?,
            changed = control.changed() => {
                changed.map_err(|_| Error::Cancelled)?;
                continue;
            }
        };
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if expected.is_some_and(|size| bytes > size) {
            return Err(Error::Invalid(
                "La sorgente è cresciuta durante il trasferimento",
            ));
        }
        let mut offset = 0;
        while offset < n {
            tokio::select! {
                result = output.write(&buf[offset..n]) => {
                    let written = result?;
                    if written == 0 { return Err(Error::Invalid("Scrittura interrotta")); }
                    offset += written;
                }
                changed = control.changed() => {
                    if changed.is_err() || *control.borrow() == Control::Cancel {
                        return Err(Error::Cancelled);
                    }
                }
            }
        }
        if limit > 0 {
            let delay = Duration::from_secs_f64(bytes as f64 / limit as f64)
                .saturating_sub(start.elapsed());
            tokio::select! {()=tokio::time::sleep(delay)=>{},_ = control.changed()=>{}}
        }
        if last.elapsed() >= Duration::from_millis(100) {
            last = Instant::now();
            progress.send_replace(Progress {
                bytes: base + bytes,
                speed: (bytes as f64 / start.elapsed().as_secs_f64()) as u64,
            });
        }
    }
    if expected.is_some_and(|size| bytes != size) {
        return Err(Error::Invalid(
            "File incompleto: dimensione diversa da quella attesa",
        ));
    }
    output.flush().await?;
    progress.send_replace(Progress {
        bytes: base + bytes,
        speed: 0,
    });
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    /// Exercises 64-bit counters without allocating a 10 GiB fixture or touching disk.
    async fn ten_gib_stream() -> Result<()> {
        let size = 10_u64 << 30;
        let (_owner, control) = watch::channel(Control::Running);
        let (progress, _) = watch::channel(Progress::default());
        let input = tokio::io::repeat(0x51).take(size);
        let count = pump(input, tokio::io::sink(), Some(size), control, &progress, 0).await?;
        assert_eq!(count, size);
        assert_eq!(progress.borrow().bytes, size);
        Ok(())
    }

    #[tokio::test]
    /// A pause must not consume input, and resuming must preserve every byte.
    async fn pause_and_resume() -> Result<()> {
        let (owner, control) = watch::channel(Control::Paused);
        let (progress, _) = watch::channel(Progress::default());
        let mut output = Vec::new();
        let copy = pump(
            &b"contents"[..],
            &mut output,
            Some(8),
            control,
            &progress,
            0,
        );
        tokio::pin!(copy);
        assert!(
            tokio::time::timeout(Duration::from_millis(5), &mut copy)
                .await
                .is_err()
        );
        owner.send_replace(Control::Running);
        assert_eq!(copy.await?, 8);
        Ok(())
    }

    #[tokio::test]
    /// Short reads must fail even when the peer reported a clean EOF.
    async fn check_size_and_cancel() {
        let (tx, rx) = watch::channel(Control::Running);
        let (p, _) = watch::channel(Progress::default());
        let mut target = Vec::new();
        assert!(
            pump(&b"abc"[..], &mut target, Some(4), rx.clone(), &p, 0)
                .await
                .is_err()
        );
        tx.send_replace(Control::Cancel);
        assert!(matches!(
            pump(&b"abc"[..], &mut target, None, rx, &p, 0).await,
            Err(Error::Cancelled)
        ));
        assert_eq!(target, b"abc");
    }
}
