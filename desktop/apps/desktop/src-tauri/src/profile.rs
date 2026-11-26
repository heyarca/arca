use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use arca_core::secrets::KeychainSecretStore;
use uuid::Uuid;

pub(crate) fn keychain() -> KeychainSecretStore {
    #[cfg(not(feature = "e2e"))]
    return KeychainSecretStore::default();
    #[cfg(feature = "e2e")]
    return KeychainSecretStore::new("com.thezone.arca.desktop.e2e");
}

pub(crate) fn local_profile(directory: &Path) -> io::Result<Uuid> {
    let path = directory.join("profile-id");
    match read_profile(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        result => return result,
    }
    fs::create_dir_all(directory)?;
    let profile = Uuid::new_v4();
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(file, "{profile}")?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(&path) {
        Ok(_) => Ok(profile),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => read_profile(&path),
        Err(error) => Err(error.error),
    }
}

fn read_profile(path: &Path) -> io::Result<Uuid> {
    fs::read_to_string(path)?.trim().parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "The local profile identifier is invalid.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_the_same_profile_and_does_not_replace_corrupt_identity() {
        let directory = tempfile::tempdir().unwrap();
        let id = local_profile(directory.path()).unwrap();
        assert_eq!(local_profile(directory.path()).unwrap(), id);
        let path = directory.path().join("profile-id");
        assert_eq!(fs::read_to_string(&path).unwrap().trim(), id.to_string());

        fs::write(&path, "invalid profile").unwrap();
        assert_eq!(
            local_profile(directory.path()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read_to_string(path).unwrap(), "invalid profile");
    }
}
