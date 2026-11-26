use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::Path,
};

pub(crate) struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    pub(crate) fn acquire(directory: &Path) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("instance.lock"))?;
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Arca is already using this local profile.",
            ),
            TryLockError::Error(error) => error,
        })?;
        Ok(Self { _file: file })
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    const CHILD_DIRECTORY: &str = "ARCA_INSTANCE_TEST_DIRECTORY";

    #[test]
    fn profile_lock_excludes_a_concurrent_process_and_allows_restart() {
        let directory = tempfile::tempdir().unwrap();
        let parent = InstanceLock::acquire(directory.path()).unwrap();
        let spawn = |expected| {
            let mut child = Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "instance::tests::probe_child_lock"])
                .env(CHILD_DIRECTORY, directory.path())
                .env("ARCA_INSTANCE_TEST_EXPECT_BLOCKED", expected);
            assert!(child.status().unwrap().success());
        };
        spawn("yes");
        drop(parent);
        spawn("no");
    }

    #[test]
    fn probe_child_lock() {
        let Some(directory) = std::env::var_os(CHILD_DIRECTORY) else {
            return;
        };
        let locked = InstanceLock::acquire(Path::new(&directory));
        if std::env::var_os("ARCA_INSTANCE_TEST_EXPECT_BLOCKED").as_deref()
            == Some(std::ffi::OsStr::new("yes"))
        {
            assert!(matches!(locked, Err(error) if error.kind() == io::ErrorKind::AlreadyExists));
        } else {
            assert!(locked.is_ok());
        }
    }
}
