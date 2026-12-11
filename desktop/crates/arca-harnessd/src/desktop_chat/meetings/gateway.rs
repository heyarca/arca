//! Where manual meeting notes reach the AI Gateway. Without a setting this is the gateway on
//! this Mac; another Mac can name a gateway it reaches over the network. The optional access
//! token is kept in the Keychain and never returned to the renderer.
use super::*;

const FILE: &str = "gateway.json";
#[cfg(target_os = "macos")]
const TOKEN_SERVICE: &str = "com.thezone.arca.harnessd.meeting-gateway";

/// The gateway access token, one per owner. A missing token is not an error.
pub(super) trait TokenStore: Send + Sync {
    fn get(&self, owner: &str) -> std::result::Result<Option<String>, ()>;
    fn set(&self, owner: &str, token: &str) -> std::result::Result<(), ()>;
    fn delete(&self, owner: &str) -> std::result::Result<(), ()>;
}

#[cfg(target_os = "macos")]
struct Keychain;

#[cfg(target_os = "macos")]
impl TokenStore for Keychain {
    fn get(&self, owner: &str) -> std::result::Result<Option<String>, ()> {
        match keyring::Entry::new(TOKEN_SERVICE, owner).and_then(|e| e.get_password()) {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(()),
        }
    }
    fn set(&self, owner: &str, token: &str) -> std::result::Result<(), ()> {
        keyring::Entry::new(TOKEN_SERVICE, owner)
            .and_then(|e| e.set_password(token))
            .map_err(|_| ())
    }
    fn delete(&self, owner: &str) -> std::result::Result<(), ()> {
        match keyring::Entry::new(TOKEN_SERVICE, owner).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(()),
        }
    }
}

/// Tests and other platforms keep the token in memory only.
#[cfg(any(test, not(target_os = "macos")))]
#[derive(Default)]
pub(super) struct MemoryTokens(std::sync::Mutex<std::collections::HashMap<String, String>>);

#[cfg(any(test, not(target_os = "macos")))]
impl TokenStore for MemoryTokens {
    fn get(&self, owner: &str) -> std::result::Result<Option<String>, ()> {
        Ok(self.0.lock().map_err(|_| ())?.get(owner).cloned())
    }
    fn set(&self, owner: &str, token: &str) -> std::result::Result<(), ()> {
        self.0
            .lock()
            .map_err(|_| ())?
            .insert(owner.into(), token.into());
        Ok(())
    }
    fn delete(&self, owner: &str) -> std::result::Result<(), ()> {
        self.0.lock().map_err(|_| ())?.remove(owner);
        Ok(())
    }
}

pub(super) fn token_store() -> Arc<dyn TokenStore> {
    #[cfg(target_os = "macos")]
    return Arc::new(Keychain);
    #[cfg(not(target_os = "macos"))]
    Arc::new(MemoryTokens::default())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    origin: String,
}

/// The configured gateway origin. A missing file means this Mac's gateway.
pub(super) fn origin(meetings_dir: &FsPath) -> Result<String> {
    let path = meetings_dir.join(FILE);
    if !path.try_exists()? {
        return Ok(super::super::turns::MEETING_GATEWAY_DEFAULT.into());
    }
    let saved: Saved = read(&path)?;
    super::super::turns::meeting_gateway_origin(&saved.origin)
        .filter(|origin| *origin == saved.origin)
        .ok_or(Failure("could not read the AI Gateway setting"))
}

impl Meetings {
    /// The origin and access token for one gateway request.
    pub(super) fn gateway(&self) -> Result<(String, Option<String>)> {
        let origin = origin(&self.dir)?;
        let token = self
            .gateway_tokens
            .get(&self.chat.owner)
            .map_err(|_| Failure("could not read the AI Gateway token"))?;
        Ok((origin, token))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    origin: String,
    custom: bool,
    has_token: bool,
}

fn view(s: &Meetings) -> Result<View> {
    let (origin, token) = s.gateway()?;
    Ok(View {
        custom: origin != super::super::turns::MEETING_GATEWAY_DEFAULT,
        origin,
        has_token: token.is_some(),
    })
}

pub(super) async fn get(State(s): State<MeetingsApp>) -> Result<Json<View>> {
    Ok(Json(view(&s)?))
}

/// `origin: null` returns to this Mac's gateway. An absent `token` keeps the saved one for
/// the same origin and an empty one removes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Update {
    origin: Option<String>,
    #[serde(default)]
    token: Option<String>,
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 512 && token.bytes().all(|b| b.is_ascii_graphic())
}

pub(super) async fn set(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Json(update): Json<Update>,
) -> Result<Json<View>> {
    require_local(phone)?;
    let _action = s
        .recording_action
        .try_lock()
        .map_err(|_| Failure("a recording action is already running"))?;
    let next = match update.origin.as_deref() {
        None => super::super::turns::MEETING_GATEWAY_DEFAULT.to_owned(),
        Some(address) if address.len() <= 2048 => {
            super::super::turns::meeting_gateway_origin(address)
                .ok_or(Failure("enter the gateway address as http(s)://host:port"))?
        }
        Some(_) => return Err(Failure("enter the gateway address as http(s)://host:port")),
    };
    let token = update.token.as_deref().map(str::trim);
    if token.is_some_and(|token| !token.is_empty() && !valid_token(token)) {
        return Err(Failure("the gateway access token is not valid"));
    }
    let owner = &s.chat.owner;
    let tokens = &s.gateway_tokens;
    let unavailable = |_| Failure("could not save the AI Gateway token");
    if origin(&s.dir)? != next {
        // Billing permission and a token were granted for one gateway; never carry them to
        // another. A running manual job stops at its next chunk when the permission is gone.
        if s.note_model()?.is_some_and(|model| model.allow_metered) {
            fs::remove_file(s.dir.join("note-model.json"))?;
        }
        tokens.delete(owner).map_err(unavailable)?;
        if next == super::super::turns::MEETING_GATEWAY_DEFAULT {
            match fs::remove_file(s.dir.join(FILE)) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.into()),
                _ => {}
            }
        } else {
            write(&s.dir.join(FILE), &Saved { origin: next })?;
        }
    }
    match token {
        Some("") => tokens.delete(owner).map_err(unavailable)?,
        Some(token) => tokens.set(owner, token).map_err(unavailable)?,
        None => {}
    }
    Ok(Json(view(&s)?))
}

#[cfg(test)]
mod tests {
    use super::super::tests::service_with;
    use super::*;
    use tempfile::tempdir;

    fn service(path: &FsPath) -> MeetingsApp {
        service_with(
            path,
            super::super::share::Share::new(Arc::new(super::super::share::Offline)),
        )
    }

    async fn update(s: &MeetingsApp, body: Value) -> Result<View> {
        set(
            State(s.clone()),
            None,
            Json(serde_json::from_value(body).unwrap()),
        )
        .await
        .map(|Json(view)| view)
    }

    fn paid() -> NoteModel {
        NoteModel {
            provider: "owner-gateway".into(),
            model: "gpt-6.2-astra".into(),
            allow_metered: true,
        }
    }

    #[tokio::test]
    async fn defaults_to_this_mac_and_saves_another_computers_gateway_with_its_token() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        assert_eq!(
            s.gateway().unwrap(),
            (
                super::super::super::turns::MEETING_GATEWAY_DEFAULT.into(),
                None
            )
        );
        let view = update(
            &s,
            json!({"origin":"http://Studio.local:8787/v1","token":" fixture-token "}),
        )
        .await
        .unwrap();
        assert_eq!(view.origin, "http://studio.local:8787");
        assert!(view.custom && view.has_token);
        assert_eq!(
            s.gateway().unwrap(),
            (
                "http://studio.local:8787".into(),
                Some("fixture-token".into())
            )
        );
        // The token never leaves the daemon.
        let shown = serde_json::to_string(&get(State(s.clone())).await.unwrap().0).unwrap();
        assert!(!shown.contains("fixture-token"));
        // Same gateway, no token field: the saved token stays. An empty token removes it.
        update(&s, json!({"origin":"http://studio.local:8787"}))
            .await
            .unwrap();
        assert_eq!(s.gateway().unwrap().1.as_deref(), Some("fixture-token"));
        assert!(
            !update(&s, json!({"origin":"http://studio.local:8787","token":""}))
                .await
                .unwrap()
                .has_token
        );
    }

    #[tokio::test]
    async fn rejects_addresses_with_credentials_paths_or_queries_and_bad_tokens() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        for origin in [
            "studio.local:8787",
            "http://user:secret@studio.local:8787",
            "http://studio.local:8787/other",
            "http://studio.local:8787/v1?token=fixture",
        ] {
            assert!(
                update(&s, json!({ "origin": origin })).await.is_err(),
                "{origin}"
            );
        }
        assert!(
            update(
                &s,
                json!({"origin":"http://studio.local:8787","token":"two words"})
            )
            .await
            .is_err()
        );
        assert!(!s.dir.join(FILE).exists());
        assert_eq!(s.gateway().unwrap().1, None);
    }

    #[tokio::test]
    async fn changing_the_gateway_revokes_billing_permission_and_its_token() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        update(
            &s,
            json!({"origin":"http://studio.local:8787","token":"fixture-token"}),
        )
        .await
        .unwrap();
        write(&s.dir.join("note-model.json"), &paid()).unwrap();
        let view = update(&s, json!({"origin":"http://100.64.0.7:8787"}))
            .await
            .unwrap();
        assert!(!view.has_token);
        assert!(s.note_model().unwrap().is_none());
        // A subscription model choice is not billing permission and stays.
        let subscription = NoteModel {
            allow_metered: false,
            ..paid()
        };
        write(&s.dir.join("note-model.json"), &subscription).unwrap();
        let view = update(&s, json!({ "origin": null })).await.unwrap();
        assert!(!view.custom);
        assert!(!s.dir.join(FILE).exists());
        assert!(s.note_model().unwrap() == Some(subscription));
    }
}
