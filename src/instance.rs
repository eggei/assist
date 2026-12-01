//! Only one assist runs at a time: two would overwrite each other's records.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write as _;
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};

use crate::config::home;

/// Held for the life of the process; the OS releases the lock when it exits, even on a crash.
static LOCK: OnceLock<File> = OnceLock::new();

pub fn acquire() -> Result<()> {
    std::fs::create_dir_all(home())?;
    let path = home().join("assist.lock");
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let pid = std::fs::read_to_string(&path).unwrap_or_default();
            bail!("assist is already running (pid {}). Quit it first.", pid.trim());
        }
        Err(TryLockError::Error(e)) => return Err(e).context("locking the data folder"),
    }
    file.set_len(0)?;
    write!(file, "{}", std::process::id())?;
    let _ = LOCK.set(file);
    Ok(())
}
