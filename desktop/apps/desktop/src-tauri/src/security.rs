use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use serde::Serialize;
use tauri::{
    Context, Manager, State, Wry,
    ipc::{Invoke, Origin},
    utils::acl::{APP_ACL_KEY, manifest::Manifest},
};
use url::Url;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Evidence {
    allowed_commands: BTreeSet<String>,
    csp_headers: Vec<String>,
    invokes: Vec<String>,
    opened: Vec<String>,
    copied: Vec<String>,
    blocked_navigations: Vec<String>,
    blocked_new_windows: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct Observer(Arc<Mutex<Evidence>>);

impl Observer {
    pub(crate) fn for_main(context: &mut Context<Wry>) -> Result<Self, serde_json::Error> {
        let manifests: BTreeMap<String, Manifest> = serde_json::from_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/acl-manifests.json"
        )))?;
        let authority = context.runtime_authority_mut();
        let mut allowed_commands = BTreeSet::new();
        for (key, manifest) in manifests {
            for command in manifest
                .permissions
                .into_values()
                .flat_map(|permission| permission.commands.allow)
            {
                let command = if key == APP_ACL_KEY {
                    command
                } else {
                    format!(
                        "plugin:{}|{command}",
                        key.strip_prefix("core:").unwrap_or(&key)
                    )
                };
                if authority
                    .resolve_access(&command, "main", "main", &Origin::Local)
                    .is_some()
                {
                    allowed_commands.insert(command);
                }
            }
        }
        Ok(Self(Arc::new(Mutex::new(Evidence {
            allowed_commands,
            csp_headers: vec![],
            invokes: vec![],
            opened: vec![],
            copied: vec![],
            blocked_navigations: vec![],
            blocked_new_windows: vec![],
        }))))
    }

    fn record(&self, update: impl FnOnce(&mut Evidence)) {
        update(&mut self.0.lock().expect("The test observer lock is poisoned"));
    }

    pub(crate) fn capture_csp(&self, headers: &tauri::http::HeaderMap) {
        self.record(|entry| {
            entry.csp_headers = headers
                .get_all(tauri::http::header::CONTENT_SECURITY_POLICY)
                .iter()
                .map(|value| {
                    value
                        .to_str()
                        .expect("The packaged CSP header is not text")
                        .to_owned()
                })
                .collect();
        });
    }

    pub(crate) fn blocked_navigation(&self, url: &Url) {
        self.record(|entry| entry.blocked_navigations.push(url.to_string()));
    }

    pub(crate) fn blocked_window(&self, url: &Url) {
        self.record(|entry| entry.blocked_new_windows.push(url.to_string()));
    }

    pub(crate) fn opened(&self, url: String) {
        self.record(|entry| entry.opened.push(url));
    }

    pub(crate) fn copied(&self, text: String) {
        self.record(|entry| entry.copied.push(text));
    }
}

#[tauri::command]
fn security_evidence(observer: State<'_, Observer>) -> Evidence {
    observer
        .0
        .lock()
        .expect("The test observer lock is poisoned")
        .clone()
}

pub(crate) fn wrap(
    app: impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    let probe: fn(Invoke<Wry>) -> bool = tauri::generate_handler![security_evidence];
    move |invoke| {
        let command = invoke.message.command();
        if command == "security_evidence" {
            return probe(invoke);
        }
        invoke
            .message
            .webview_ref()
            .state::<Observer>()
            .record(|entry| {
                entry.invokes.push(command.to_owned());
            });
        app(invoke)
    }
}
