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
    /// already owns the database. The lock file is named from the canonical database
    /// path, so an aliased configured path locks the same file as the real one, and a
    /// symlinked database file is refused.
    pub fn acquire(database_path: &Path) -> Result<Self, Error> {
        let canonical = canonical_database_path(database_path)?;
        if let Ok(meta) = std::fs::symlink_metadata(&canonical)
            && meta.file_type().is_symlink()
        {
            return Err(Error::Lock(format!(
                "{} is a symlink; the database file must not be a symlink",
                canonical.display()
            )));
        }
        let path = lock_file_path(&canonical);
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

    /// Releases the lock explicitly before the file handle closes. Closing the handle
    /// also unlocks, but macOS can delay that implicit release by seconds, which would
    /// make an immediate restart refuse on a lock nobody holds anymore.
    pub fn release(self) {
        let _ = unsafe { libc::flock(self._file.as_raw_fd(), libc::LOCK_UN) };
    }
}

/// The configured path with its directory resolved: an alias directory names the same
/// database and must produce the same lock file. The database file itself may not exist
/// yet on a first start.
fn canonical_database_path(database_path: &Path) -> Result<PathBuf, Error> {
    let file_name = database_path
        .file_name()
        .ok_or_else(|| Error::Lock("the database path has no file name".into()))?;
    let parent = database_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| Error::Lock("the database path has no parent directory".into()))?;
    let canonical_parent = parent.canonicalize().map_err(|error| {
        Error::Lock(format!(
            "cannot resolve the database directory {}: {error}",
            parent.display()
        ))
    })?;
    Ok(canonical_parent.join(file_name))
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
        let database = dir.path().canonicalize().unwrap().join("harness.db");
        let lock = DatabaseLock::acquire(&database).unwrap();
        assert_eq!(lock.path(), database.with_extension("db.lock"));
        assert!(database.with_extension("db.lock").exists());
    }

    #[test]
    fn an_alias_directory_locks_the_canonical_sidecar() {
        let real = tempfile::tempdir().unwrap();
        let alias_root = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(real.path(), alias_root.path().join("link")).unwrap();
        let database = alias_root.path().join("link").join("harness.db");
        let lock = DatabaseLock::acquire(&database).unwrap();
        assert!(real.path().join("harness.db.lock").exists());
        assert!(!alias_root.path().join("harness.db.lock").exists());
        let error = DatabaseLock::acquire(&database).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("another harness holds the database lock"),
            "{error}"
        );
        drop(lock);
    }

    #[test]
    fn a_symlinked_database_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("elsewhere.db");
        std::fs::write(&target, b"not opened").unwrap();
        let database = dir.path().join("harness.db");
        std::os::unix::fs::symlink(&target, &database).unwrap();
        let error = DatabaseLock::acquire(&database).unwrap_err();
        assert!(
            error.to_string().contains("must not be a symlink"),
            "{error}"
        );
    }

    #[test]
    fn a_second_acquire_refuses_until_the_holder_releases_it() {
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
        // Released as the daemon does it. Closing the handle alone is not prompt: a child
        // that another test forks at that moment still holds a copy until it execs.
        first.release();
        DatabaseLock::acquire(&database).unwrap();
    }
}
