//! Safety of the per-user Unix socket location. Local clients reach the Harness only
//! through this socket, so its parent directory must be a private, user-owned directory
//! and the socket file must never sit on a path a different user could have planted.

use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use crate::Error;

/// Owner-only permissions of the socket directory.
const SOCKET_DIR_MODE: u32 = 0o700;

/// Bounds the probe of an existing socket file against a wedged peer.
const STALE_PROBE_TIMEOUT: Duration = Duration::from_millis(250);

/// Prepares the socket location for binding: refuses symlinks anywhere on the path,
/// creates the parent directory owner-only when missing, verifies an existing directory,
/// and removes a stale socket file.
pub fn prepare_socket_path(socket_path: &Path) -> Result<(), Error> {
    let current_uid = current_uid();
    refuse_symlink_components(socket_path)?;
    prepare_parent(socket_path.parent(), current_uid)?;
    remove_stale_socket(socket_path, current_uid)?;
    Ok(())
}

fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

pub(crate) fn refuse_symlink_components(socket_path: &Path) -> Result<(), Error> {
    let mut prefix = PathBuf::new();
    for component in socket_path.components() {
        prefix.push(component);
        if let Ok(meta) = std::fs::symlink_metadata(&prefix)
            && meta.file_type().is_symlink()
        {
            return Err(Error::Socket(format!(
                "{} is a symlink; the socket location must not contain symlinks",
                prefix.display()
            )));
        }
    }
    Ok(())
}

fn prepare_parent(parent: Option<&Path>, current_uid: u32) -> Result<(), Error> {
    let parent = parent
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| Error::Socket("the socket path has no parent directory".into()))?;
    match std::fs::symlink_metadata(parent) {
        Ok(meta) => {
            if !meta.is_dir() {
                return Err(Error::Socket(format!(
                    "{} exists and is not a directory",
                    parent.display()
                )));
            }
            verify_dir_access(parent, meta.permissions().mode(), meta.uid(), current_uid)?;
        }
        Err(_) => {
            std::fs::create_dir_all(parent).map_err(|error| {
                Error::Socket(format!("cannot create {}: {error}", parent.display()))
            })?;
            make_owner_only(parent)?;
        }
    }
    Ok(())
}

fn verify_dir_access(
    path: &Path,
    mode: u32,
    owner_uid: u32,
    current_uid: u32,
) -> Result<(), Error> {
    if owner_uid != current_uid {
        return Err(Error::Socket(format!(
            "{} is owned by uid {owner_uid}, not by the running user {current_uid}",
            path.display()
        )));
    }
    if mode & 0o077 != 0 {
        return Err(Error::Socket(format!(
            "{} has mode {:o}; the socket directory must not grant group or other access",
            path.display(),
            mode & 0o777
        )));
    }
    Ok(())
}

fn make_owner_only(path: &Path) -> Result<(), Error> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(SOCKET_DIR_MODE)).map_err(
        |error| {
            Error::Socket(format!(
                "cannot set mode {SOCKET_DIR_MODE:o} on {}: {error}",
                path.display()
            ))
        },
    )
}

/// A socket file that remains after a crash refuses connections; it is removed only when
/// it is a socket owned by the running user and nothing answers on it. Anything else is
/// refused, most importantly a live harness serving on the same path.
fn remove_stale_socket(socket_path: &Path, current_uid: u32) -> Result<(), Error> {
    let Ok(meta) = std::fs::symlink_metadata(socket_path) else {
        return Ok(());
    };
    if !meta.file_type().is_socket() {
        return Err(Error::Socket(format!(
            "{} exists and is not a socket",
            socket_path.display()
        )));
    }
    if meta.uid() != current_uid {
        return Err(Error::Socket(format!(
            "{} is a socket owned by uid {}, not by the running user {current_uid}",
            socket_path.display(),
            meta.uid()
        )));
    }
    if socket_accepts_connections(socket_path) {
        return Err(Error::Socket(format!(
            "{} is a live socket; another harness is serving on it",
            socket_path.display()
        )));
    }
    std::fs::remove_file(socket_path).map_err(|error| {
        Error::Socket(format!(
            "cannot remove stale socket {}: {error}",
            socket_path.display()
        ))
    })
}

/// Bounded probe: a connect that neither succeeds nor refuses within the budget counts
/// as accepting, so a wedged socket is refused rather than removed.
fn socket_accepts_connections(socket_path: &Path) -> bool {
    let path = socket_path.to_path_buf();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let accepted = std::os::unix::net::UnixStream::connect(&path).is_ok();
        let _ = sender.send(accepted);
    });
    receiver.recv_timeout(STALE_PROBE_TIMEOUT).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// macOS temp roots sit behind the `/var` symlink; the walk refuses any symlink
    /// component, so the fixture uses the canonicalized location.
    fn socket_dir() -> PathBuf {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("Harness");
        std::fs::create_dir(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::mem::forget(dir);
        path
    }

    #[test]
    fn creates_a_missing_parent_owner_only() {
        let root = tempfile::tempdir().unwrap();
        let socket_path = root
            .path()
            .canonicalize()
            .unwrap()
            .join("Application Support")
            .join("Arca")
            .join("harness.sock");
        prepare_socket_path(&socket_path).unwrap();
        let parent = socket_path.parent().unwrap();
        let mode = std::fs::metadata(parent).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn accepts_an_existing_owner_only_directory() {
        let dir = socket_dir();
        prepare_socket_path(&dir.join("harness.sock")).unwrap();
    }

    #[test]
    fn refuses_a_wider_directory_mode() {
        let dir = socket_dir();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = prepare_socket_path(&dir.join("harness.sock")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("must not grant group or other access"),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_directory_owned_by_another_user() {
        let error = verify_dir_access(
            Path::new("/tmp/harness"),
            0o700,
            current_uid() + 1,
            current_uid(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("owned by uid"), "{error}");
    }

    #[test]
    fn refuses_symlinks_anywhere_on_the_path() {
        let dir = socket_dir();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.join("link")).unwrap();
        let error = prepare_socket_path(&dir.join("link").join("harness.sock")).unwrap_err();
        assert!(error.to_string().contains("is a symlink"), "{error}");

        std::os::unix::fs::symlink(outside.path().join("elsewhere"), dir.join("harness.sock"))
            .unwrap();
        let error = prepare_socket_path(&dir.join("harness.sock")).unwrap_err();
        assert!(error.to_string().contains("is a symlink"), "{error}");
    }

    #[test]
    fn removes_a_stale_socket_and_refuses_a_live_one() {
        let dir = socket_dir();
        let socket_path = dir.join("harness.sock");

        let listener = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
        drop(listener);
        // Closing the listener is not prompt in this process: a child that another test forks
        // at that moment still holds a copy until it execs. Wait until nothing answers.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::os::unix::net::UnixStream::connect(&socket_path).is_ok() {
            assert!(
                std::time::Instant::now() < deadline,
                "the closed listener still answers"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(socket_path.exists());
        prepare_socket_path(&socket_path).unwrap();
        assert!(!socket_path.exists());

        let _live = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
        let error = prepare_socket_path(&socket_path).unwrap_err();
        assert!(
            error.to_string().contains("another harness is serving"),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_path_that_is_not_a_socket() {
        let dir = socket_dir();
        let socket_path = dir.join("harness.sock");
        std::fs::write(&socket_path, b"not a socket").unwrap();
        let error = prepare_socket_path(&socket_path).unwrap_err();
        assert!(error.to_string().contains("is not a socket"), "{error}");
    }
}
