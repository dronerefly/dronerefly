//! What keeps large logs from taking all the memory: they are received on the disk, then read in
//! turn, a few at once.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dronerefly_library::LibraryError;
use tokio::io::AsyncWriteExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::secret;

/// In the folder of the server: what a stop left there goes at the next start
const FOLDER: &str = "incoming";

/// How many logs are read at once, when the memory is enough
const AT_ONCE: u32 = 2;
/// A log takes up to this many times its size in memory while it is read
const TIMES: u64 = 10;
const MEGABYTE: u64 = 1_000_000;

/// The turns of the logs to read, in MB of memory
pub struct Turns {
    turns: Arc<Semaphore>,
    all: u32,
}

impl Turns {
    /// For a computer, or a container, with these bytes of memory
    pub fn new(memory: Option<u64>) -> Turns {
        // Some is for the rest
        let ours = memory.unwrap_or(16_000 * MEGABYTE) / MEGABYTE * 3 / 4;
        let all = u32::try_from(ours).unwrap_or(u32::MAX);
        let all = all.clamp(AT_ONCE, Semaphore::MAX_PERMITS.min(1 << 30) as u32);
        let turns = Arc::new(Semaphore::new(all as usize));
        Turns { turns, all }
    }

    /// One too large for its share is read alone
    fn share(&self, size: u64) -> u32 {
        let needs = size.saturating_mul(TIMES).div_ceil(MEGABYTE);
        let needs = u32::try_from(needs).unwrap_or(u32::MAX);
        needs.clamp(self.all.div_ceil(AT_ONCE), self.all)
    }

    /// Waits until a log of these bytes can be read, which it is until this is dropped
    pub async fn wait(&self, size: u64) -> Result<OwnedSemaphorePermit, LibraryError> {
        let turn = self.turns.clone().acquire_many_owned(self.share(size));
        // Never closed
        turn.await.map_err(|_| LibraryError::Stopped)
    }
}

/// The memory of the computer, or what its container may take of it, where the system tells
pub fn memory() -> Option<u64> {
    let read = |path: &str| std::fs::read_to_string(path).ok();
    let limit = |path: &str| read(path)?.trim().parse::<u64>().ok();
    let total = read("/proc/meminfo").and_then(|told| {
        let line = told
            .lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))?;
        let kilobytes: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
        Some(kilobytes * 1024)
    });
    let limits = [
        limit("/sys/fs/cgroup/memory.max"),
        limit("/sys/fs/cgroup/memory/memory.limit_in_bytes"),
        total,
    ];
    limits.into_iter().flatten().min()
}

/// A log received on the disk, erased when it is dropped
pub struct Received {
    path: PathBuf,
    pub size: u64,
}

impl Drop for Received {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Received {
    pub fn bytes(&self) -> Result<Vec<u8>, LibraryError> {
        let mut bytes = Vec::with_capacity(usize::try_from(self.size).unwrap_or_default());
        let file = std::fs::File::open(&self.path);
        let read = file.and_then(|mut file| file.read_to_end(&mut bytes));
        read.map_err(|error| self.failed(error))?;
        Ok(bytes)
    }

    fn failed(&self, error: std::io::Error) -> LibraryError {
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => LibraryError::Full,
            _ => LibraryError::Unavailable(format!("{}: {error}", self.path.display())),
        }
    }
}

/// A log being received
pub struct Receiving {
    file: tokio::fs::File,
    received: Received,
}

impl Receiving {
    pub async fn start(folder: &Path) -> Result<Receiving, LibraryError> {
        let received = Received {
            path: folder.join(secret::id()),
            size: 0,
        };
        let file = tokio::fs::File::create_new(&received.path).await;
        let file = file.map_err(|error| received.failed(error))?;
        Ok(Receiving { file, received })
    }

    pub fn size(&self) -> u64 {
        self.received.size
    }

    pub async fn write(&mut self, bytes: &[u8]) -> Result<(), LibraryError> {
        let written = self.file.write_all(bytes).await;
        written.map_err(|error| self.received.failed(error))?;
        self.received.size += bytes.len() as u64;
        Ok(())
    }

    pub async fn end(mut self) -> Result<Received, LibraryError> {
        let written = self.file.flush().await;
        written.map_err(|error| self.received.failed(error))?;
        Ok(self.received)
    }
}

/// The folder of the logs being received, empty
pub fn folder(data: &Path) -> std::io::Result<PathBuf> {
    let folder = data.join(FOLDER);
    match std::fs::remove_dir_all(&folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_logs_are_read_alone_and_the_others_two_at_once() {
        let small = Turns::new(Some(1_000 * MEGABYTE));
        assert_eq!((small.all, small.share(0)), (750, 375));
        assert_eq!(small.share(50 * MEGABYTE), 500);
        assert_eq!(small.share(250 * MEGABYTE), 750);
        let large = Turns::new(Some(32_000 * MEGABYTE));
        assert_eq!(large.share(250 * MEGABYTE), 12_000);
        // Never more than there is: it would wait for ever
        let tiny = Turns::new(Some(0));
        assert_eq!((tiny.share(0), tiny.share(u64::MAX)), (1, 2));
    }
}
