use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::Path,
};

pub(crate) struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    pub(crate) fn try_acquire(directory: &Path) -> io::Result<Option<Self>> {
        fs::create_dir_all(directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("instance.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

pub(crate) fn duplicate_launch_message() -> &'static str {
    let language = objc2_foundation::NSLocale::preferredLanguages()
        .firstObject()
        .map(|language| language.to_string());
    message_for_language(language.as_deref())
}

fn message_for_language(language: Option<&str>) -> &'static str {
    if language.and_then(|tag| tag.split('-').next()) == Some("ko") {
        "Arca가 이 프로필에서 이미 실행 중입니다."
    } else {
        "Arca is already running for this profile."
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
        let independent = tempfile::tempdir().unwrap();
        let parent = InstanceLock::try_acquire(directory.path())
            .unwrap()
            .unwrap();
        let spawn = |path: &Path, expected| {
            let mut child = Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "instance::tests::probe_child_lock"])
                .env(CHILD_DIRECTORY, path)
                .env("ARCA_INSTANCE_TEST_EXPECT_BLOCKED", expected);
            assert!(child.status().unwrap().success());
        };
        spawn(directory.path(), "yes");
        spawn(independent.path(), "no");
        drop(parent);
        spawn(directory.path(), "no");
    }

    #[test]
    fn probe_child_lock() {
        let Some(directory) = std::env::var_os(CHILD_DIRECTORY) else {
            return;
        };
        let locked = InstanceLock::try_acquire(Path::new(&directory)).unwrap();
        if std::env::var_os("ARCA_INSTANCE_TEST_EXPECT_BLOCKED").as_deref()
            == Some(std::ffi::OsStr::new("yes"))
        {
            assert!(locked.is_none());
        } else {
            assert!(locked.is_some());
        }
    }

    #[test]
    fn duplicate_launch_uses_the_supported_preferred_language() {
        assert_eq!(
            message_for_language(Some("ko-KR")),
            "Arca가 이 프로필에서 이미 실행 중입니다."
        );
        assert_eq!(
            message_for_language(Some("en-US")),
            "Arca is already running for this profile."
        );
        assert_eq!(
            message_for_language(None),
            message_for_language(Some("en-US"))
        );
    }
}
