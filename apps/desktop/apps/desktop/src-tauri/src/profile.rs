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

/// The linked account's cloud profile surfaces (`arca-profile`). Every command
/// authenticates with the linked owner's stored device credential and refuses to
/// answer after an owner change while the request was in flight.
pub(crate) mod cloud {
    use arca_core::arca::DeviceCredential;
    use arca_profile::{ConnectOwnerCard, PeoplePage, Profile, ProfileClient, ProfileError};
    use serde::Serialize;
    use tauri::{AppHandle, Manager};

    use crate::sign_in::ProfileSignIn;

    #[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    pub(crate) enum CloudCommandError {
        NotLinked,
        Cloud { error: ProfileError },
    }

    impl From<ProfileError> for CloudCommandError {
        fn from(error: ProfileError) -> Self {
            Self::Cloud { error }
        }
    }

    /// Freshness fence for a cloud request: the reply is dropped when the owner
    /// changed while it was in flight, so nothing from the old account is shown.
    struct CloudOwner {
        generation: u64,
        changes: tokio::sync::watch::Receiver<u64>,
    }

    impl CloudOwner {
        fn current(&self) -> bool {
            *self.changes.borrow() == self.generation
        }
    }

    /// Samples the owner fence; refuses while the session is suspended or signed out.
    async fn owner(app: &AppHandle) -> Result<(DeviceCredential, CloudOwner), CloudCommandError> {
        let sign_in = app.state::<ProfileSignIn>();
        let fence = sign_in.owner_fence().ok_or(CloudCommandError::NotLinked)?;
        let owner = CloudOwner {
            generation: fence.generation,
            changes: sign_in.owner_changes(),
        };
        let credential = sign_in
            .device_credential()
            .await
            .ok_or(CloudCommandError::NotLinked)?;
        Ok((credential, owner))
    }

    async fn with_cloud<T, Call>(app: &AppHandle, call: Call) -> Result<T, CloudCommandError>
    where
        Call: AsyncFnOnce(ProfileClient, DeviceCredential) -> Result<T, ProfileError>,
        T: Send + 'static,
    {
        let sign_in = app.state::<ProfileSignIn>();
        // Held across the request so sign-out waits for in-flight cloud reads.
        let admission = sign_in.admission();
        let _admitted = admission.read().await;
        let (credential, fence) = owner(app).await?;
        let client = ProfileClient::from_env()?;
        let result = call(client, credential).await?;
        if fence.current() {
            Ok(result)
        } else {
            Err(CloudCommandError::NotLinked)
        }
    }

    #[tauri::command]
    #[specta::specta]
    pub(crate) async fn profile_get(app: AppHandle) -> Result<Profile, CloudCommandError> {
        with_cloud(
            &app,
            async |client: ProfileClient, credential: DeviceCredential| {
                client.get_profile(credential).await
            },
        )
        .await
    }

    #[tauri::command]
    #[specta::specta]
    pub(crate) async fn profile_save(
        app: AppHandle,
        profile: Profile,
    ) -> Result<Profile, CloudCommandError> {
        with_cloud(
            &app,
            async |client: ProfileClient, credential: DeviceCredential| {
                client.save_profile(credential, &profile).await
            },
        )
        .await
    }

    #[tauri::command]
    #[specta::specta]
    pub(crate) async fn connect_list_cards(
        app: AppHandle,
    ) -> Result<Vec<ConnectOwnerCard>, CloudCommandError> {
        with_cloud(
            &app,
            async |client: ProfileClient, credential: DeviceCredential| {
                client.connect_cards(credential).await
            },
        )
        .await
    }

    #[tauri::command]
    #[specta::specta]
    pub(crate) async fn people_list(
        app: AppHandle,
        query: Option<String>,
        offset: Option<u32>,
    ) -> Result<PeoplePage, CloudCommandError> {
        with_cloud(
            &app,
            async |client: ProfileClient, credential: DeviceCredential| {
                client
                    .people_page(credential, query.as_deref(), offset.unwrap_or(0))
                    .await
            },
        )
        .await
    }
}
