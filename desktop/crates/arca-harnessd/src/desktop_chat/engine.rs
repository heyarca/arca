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
        seed_settings(&dir, &home).await?;
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .port();
        let origin = format!("http://127.0.0.1:{port}");
        let readiness = random_id();
        let credential = random_id();
        let envelope = json!({"mode":"desktop","port":port,"host":"127.0.0.1","t3Home":dir,"noBrowser":true,"desktopBootstrapToken":credential,"desktopReadinessSecret":readiness,"shellEnvironmentPrepared":true,"tailscaleServeEnabled":false,"tailscaleServePort":443});
        let mut cmd = Command::new(binary);
        cmd.args(["--bootstrap-fd", "0"])
            .current_dir(&workspace)
            .env_clear()
            .env("HOME", &home)
            .env("PATH", cli_path(&home))
            .env("LANG", "en_US.UTF-8")
            .env("T3CODE_TELEMETRY_ENABLED", "false")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for key in ["TMPDIR", "USER", "LOGNAME"] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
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
    std::env::join_paths([
        home.join(".npm-global/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ])
    .unwrap()
}

async fn seed_settings(dir: &Path, home: &Path) -> Result<()> {
    // Ask the official CLI which login it is using before the SDK can start a
    // capability probe. In particular, an apiKeyHelper is not a subscription.
    let status = Command::new("claude")
        .args(["auth", "status", "--json"])
        .env_clear()
        .env("HOME", home)
        .env("PATH", cli_path(home))
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let claude = match tokio::time::timeout(Duration::from_secs(4), status).await {
        Ok(Ok(out)) if out.status.success() => serde_json::from_slice::<Value>(&out.stdout)
            .ok()
            .is_some_and(|v| {
                v["loggedIn"] == true
                    && matches!(v["authMethod"].as_str(), Some("claude.ai" | "oauth"))
                    && v["subscriptionType"].is_string()
            }),
        _ => false,
    };

    let p = dir.join("userdata/settings.json");
    let tmp = p.with_extension("tmp");
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    let executable = home.join(".npm-global/bin/codex");
    let binary = if executable.is_file() {
        executable.to_string_lossy().into_owned()
    } else {
        "codex".into()
    };
    let providers = json!({"codex":{"driver":"codex","enabled":true,"config":{"setupMode":"existing","binaryPath":binary,"launchArgs":"-c model_provider=openai -c forced_login_method=chatgpt"}},"claudeAgent":{"driver":"claudeAgent","enabled":claude},"antigravity":{"driver":"antigravity","enabled":true},"grok":{"driver":"grok","enabled":true},"kiro":{"driver":"kiro","enabled":true}});
    write!(
        f,
        "{}",
        json!({"providerInstances":providers,"continueThreadsAfterServerUpdate":false,"autoResumeLimitedThreads":false})
    )?;
    fs::rename(tmp, p)?;
    Ok(())
}
