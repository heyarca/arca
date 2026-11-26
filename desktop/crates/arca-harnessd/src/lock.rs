//! The single-writer lock for the daemon database: an exclusive advisory lock on a lock
//! file next to the database, held for the daemon's lifetime. It is taken before the
//! database is opened, so two processes can never open it for writing even if the socket
//! check races.

use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use crate::Error;

#[derive(Debug)]
pub struct DatabaseLock {
    _file: File,
    path: PathBuf,
}

impl DatabaseLock {
    /// Takes the exclusive lock without waiting; a held lock means another harness
    /// already owns the database.
    pub fn acquire(database_path: &Path) -> Result<Self, Error> {
        let path = lock_file_path(database_path);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|error| Error::Lock(format!("cannot open {}: {error}", path.display())))?;
        // flock: exclusive, non-blocking. The lock dies with the file handle.
        let locked = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if locked != 0 {
            let error = std::io::Error::last_os_error();
            return Err(match error.kind() {
                std::io::ErrorKind::WouldBlock => Error::Lock(format!(
                    "another harness holds the database lock {}",
                    path.display()
                )),
                _ => Error::Lock(format!("cannot lock {}: {error}", path.display())),
            });
        }
        Ok(Self { _file: file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn lock_file_path(database_path: &Path) -> PathBuf {
    let mut path = database_path.as_os_str().to_owned();
    path.push(".lock");
    PathBuf::from(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_file_sits_next_to_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let lock = DatabaseLock::acquire(&dir.path().join("harness.db")).unwrap();
        assert_eq!(lock.path(), dir.path().join("harness.db.lock"));
        assert!(dir.path().join("harness.db.lock").exists());
    }

    #[test]
    fn a_second_acquire_refuses_until_the_holder_drops_it() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("harness.db");
        let first = DatabaseLock::acquire(&database).unwrap();
        let error = DatabaseLock::acquire(&database).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("another harness holds the database lock"),
            "{error}"
        );
        drop(first);
        DatabaseLock::acquire(&database).unwrap();
    }
}
