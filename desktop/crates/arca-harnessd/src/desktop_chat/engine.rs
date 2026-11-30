use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use arca_t3::{T3Auth, T3Client};
use digest::KeyInit;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2_11::Sha256;
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
};

use super::{Failure, Result};

pub(super) fn random_id() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("operating system randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) struct Engine {
    child: Child,
    pub rpc: T3Client,
    http: reqwest::Client,
    origin: String,
    bearer: String,
}
impl Engine {
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub async fn start(binary: &Path, state: &Path) -> Result<Self> {
        let dir = state.join("engine");
        let workspace = state.join("workspace");
        fs::create_dir_all(&workspace)?;
        fs::create_dir_all(dir.join("userdata"))?;
        let home = std::env::home_dir().ok_or(Failure("missing user home"))?;
        seed_settings(&dir, &home)?;
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .port();
        let origin = format!("http://127.0.0.1:{port}");
        let readiness = random_id();
        let credential = random_id();
        let envelope = json!({"mode":"desktop","port":port,"host":"127.0.0.1","t3Home":dir,"noBrowser":true,"desktopBootstrapToken":credential,"desktopReadinessSecret":readiness,"shellEnvironmentPrepared":false,"tailscaleServeEnabled":false,"tailscaleServePort":443});
        let mut cmd = Command::new(binary);
        cmd.args(["--bootstrap-fd", "0"])
            .current_dir(&workspace)
            .env("HOME", &home)
            .env("PATH", cli_path(&home))
            .env("LANG", "en_US.UTF-8")
            .env("T3CODE_TELEMETRY_ENABLED", "false")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = cmd.spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or(Failure("engine bootstrap pipe unavailable"))?;
        stdin.write_all(format!("{envelope}\n").as_bytes()).await?;
        drop(stdin);
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| Failure("loopback transport unavailable"))?;
        tokio::time::timeout(Duration::from_secs(45), async {
            loop {
                if let Some(status) = child.try_wait()? {
                    eprintln!("Arca engine exited before readiness: {status}");
                    return Err(Failure("engine exited before readiness"));
                }
                let challenge = random_id();
                let proof = http
                    .get(format!(
                        "{origin}/.well-known/t3/desktop-readiness?challenge={challenge}"
                    ))
                    .send()
                    .await;
                if let Ok(r) = proof
                    && r.status().is_success()
                    && let Ok(body) = r.text().await
                {
                    let mut h =
                        Hmac::<Sha256>::new_from_slice(readiness.as_bytes()).expect("HMAC key");
                    h.update(format!("t3-desktop-readiness:{challenge}").as_bytes());
                    let expected: String = h
                        .finalize()
                        .into_bytes()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect();
                    if body.trim() != expected {
                        return Err(Failure("engine readiness proof mismatch"));
                    }
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(35)).await;
            }
        })
        .await
        .map_err(|_| Failure("engine startup timed out"))??;
        let r = http
            .post(format!("{origin}/oauth/token"))
            .form(&[
                (
                    "grant_type",
                    "urn:ietf:params:oauth:grant-type:token-exchange",
                ),
                ("subject_token", &credential),
                (
                    "subject_token_type",
                    "urn:t3:params:oauth:token-type:environment-bootstrap",
                ),
                (
                    "requested_token_type",
                    "urn:ietf:params:oauth:token-type:access_token",
                ),
                ("client_label", "Arca"),
            ])
            .send()
            .await
            .map_err(|_| Failure("engine authentication unavailable"))?;
        let token: Value = r
            .error_for_status()
            .map_err(|_| Failure("engine refused bootstrap"))?
            .json()
            .await
            .map_err(|_| Failure("invalid engine session"))?;
        let bearer = token["access_token"]
            .as_str()
            .ok_or(Failure("missing engine session"))?
            .to_owned();
        let rpc = T3Client::connect(
            format!("ws://127.0.0.1:{port}").parse().unwrap(),
            T3Auth::Bearer(bearer.clone()),
        )
        .await?;
        eprintln!("Arca engine ready (bundled 8bbdd336, protocol 2)");
        Ok(Self {
            child,
            rpc,
            http,
            origin,
            bearer,
        })
    }
    pub async fn read(&self, path: &str) -> Result<Value> {
        self.http
            .get(format!("{}{path}", self.origin))
            .header("x-t3-orchestration-protocol", "2")
            .bearer_auth(&self.bearer)
            .send()
            .await
            .map_err(|_| Failure("engine read unavailable"))?
            .error_for_status()
            .map_err(|_| Failure("engine read refused"))?
            .json()
            .await
            .map_err(|_| Failure("invalid engine snapshot"))
    }
}
fn cli_path(home: &Path) -> std::ffi::OsString {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![home.join(".local/bin"), home.join(".npm-global/bin")];
    paths.extend(std::env::split_paths(&inherited));
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    std::env::join_paths(paths).unwrap_or(inherited)
}

fn seed_settings(dir: &Path, home: &Path) -> Result<()> {
    let path = dir.join("userdata/settings.json");
    let mut settings = if path.exists() {
        let mut settings: Value = serde_json::from_slice(&fs::read(&path)?)
            .map_err(|_| Failure("invalid engine settings"))?;
        // Only migrate the previous Arca seed. Subsequent starts respect user choices.
        if settings["providerInstances"]["codex"]["config"]["launchArgs"]
            != "-c model_provider=openai -c forced_login_method=chatgpt"
        {
            return Ok(());
        }
        if let Some(config) = settings["providerInstances"]["codex"]["config"].as_object_mut() {
            config.remove("launchArgs");
        }
        if settings["providerInstances"]["claudeAgent"]
            == json!({"driver":"claudeAgent","enabled":false})
        {
            settings["providerInstances"]["claudeAgent"]["enabled"] = json!(true);
        }
        settings
    } else {
        json!({"providerInstances":{"codex":{"driver":"codex","config":{"setupMode":"existing"}}},
            "continueThreadsAfterServerUpdate":false,"autoResumeLimitedThreads":false})
    };
    let codex = home.join(".npm-global/bin/codex");
    if codex.is_file() && settings["providerInstances"]["codex"]["config"]["binaryPath"].is_null() {
        settings["providerInstances"]["codex"]["config"]["binaryPath"] = json!(codex);
    }
    let tmp = path.with_extension("tmp");
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    write!(f, "{settings}")?;
    fs::rename(tmp, path)?;
    Ok(())
}
