use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use arca_t3::{T3Auth, T3Client};
use digest::KeyInit;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2_11::Sha256;
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
    sync::Mutex,
    time::Instant,
};

use super::{Failure, Result};

const READINESS_TIMEOUT: Duration = Duration::from_secs(45);
const READINESS_GRACE: Duration = Duration::from_secs(30);
const READINESS_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn random_id() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("operating system randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Holds the child across request cancellation, including during bootstrap and idle stop.
#[derive(Default)]
pub(super) struct EngineChild {
    child: Mutex<Option<Child>>,
    closing: AtomicBool,
}

impl EngineChild {
    pub fn close(&self) {
        self.closing.store(true, Ordering::Release);
    }

    pub fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    async fn spawn(&self, command: &mut Command) -> Result<tokio::process::ChildStdin> {
        let mut slot = self.child.lock().await;
        if self.is_closing() {
            return Err(Failure("desktop chat is shutting down"));
        }
        let mut child = command.spawn()?;
        forward_output(child.stdout.take());
        forward_output(child.stderr.take());
        let stdin = child.stdin.take();
        *slot = Some(child);
        stdin.ok_or(Failure("engine bootstrap pipe unavailable"))
    }

    async fn status(&self) -> Result<Option<ExitStatus>> {
        let mut slot = self.child.lock().await;
        let child = slot.as_mut().ok_or(Failure("engine process unavailable"))?;
        Ok(child.try_wait()?)
    }

    pub async fn alive(&self) -> bool {
        matches!(self.status().await, Ok(None))
    }

    pub async fn stop(&self) -> Result<()> {
        let mut slot = self.child.lock().await;
        let Some(child) = slot.as_mut() else {
            return Ok(());
        };
        if child.try_wait()?.is_none()
            && let Some(pid) = child.id()
        {
            // The child is still owned and unreaped, so the pid cannot be reused here.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
        match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
            Ok(waited) => {
                waited?;
            }
            Err(_) => child.kill().await?,
        }
        *slot = None;
        Ok(())
    }
}

pub(super) struct Engine {
    pub rpc: T3Client,
    http: reqwest::Client,
    origin: String,
    bearer: String,
}

impl Engine {
    pub async fn start(process: &EngineChild, binary: &Path, state: &Path) -> Result<Self> {
        if process.is_closing() {
            return Err(Failure("desktop chat is shutting down"));
        }
        let started = Instant::now();
        // A caller may have disconnected halfway through a previous bootstrap.
        let result = async {
            process.stop().await?;
            Self::boot(process, binary, state).await
        }
        .await;
        let elapsed = started.elapsed().as_millis();
        match &result {
            Ok(_) => eprintln!("Arca engine ready (bundled 8bbdd336, protocol 2) in {elapsed} ms"),
            Err(error) => eprintln!("Arca engine startup failed after {elapsed} ms: {}", error.0),
        }
        if result.is_err() && !process.is_closing() {
            let _ = process.stop().await;
        }
        result
    }

    async fn boot(process: &EngineChild, binary: &Path, state: &Path) -> Result<Self> {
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
            .kill_on_drop(true);
        // Forward engine output to the redacted daemon log while retaining child ownership.
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut stdin = process.spawn(&mut cmd).await?;
        stdin.write_all(format!("{envelope}\n").as_bytes()).await?;
        drop(stdin);
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| Failure("loopback transport unavailable"))?;
        wait_for_readiness(
            process,
            &http,
            port,
            &readiness,
            READINESS_TIMEOUT,
            READINESS_GRACE,
        )
        .await?;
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
        Ok(Self {
            rpc,
            http,
            origin,
            bearer,
        })
    }
    /// A request to an engine route, built so the caller sends it after releasing the engine lock.
    pub fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}{path}", self.origin))
            .bearer_auth(&self.bearer)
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

async fn wait_for_readiness(
    process: &EngineChild,
    http: &reqwest::Client,
    port: u16,
    readiness: &str,
    initial: Duration,
    grace: Duration,
) -> Result<()> {
    let mut stats = ReadinessStats::default();
    if let Ok(result) = tokio::time::timeout(
        initial,
        readiness_probes(process, http, port, readiness, &mut stats),
    )
    .await
    {
        return result;
    }
    eprintln!(
        "Arca engine readiness after {} ms: {} probe timeouts, {} transport errors, last HTTP status {:?}",
        initial.as_millis(),
        stats.timeouts,
        stats.transport_errors,
        stats.last_status,
    );
    // A TCP connection only qualifies the child for more time. The signed
    // proof is still required before exchanging any credentials.
    tokio::time::timeout(grace, async {
        if !process.alive().await
            || !matches!(
                tokio::time::timeout(
                    READINESS_PROBE_TIMEOUT,
                    tokio::net::TcpStream::connect(("127.0.0.1", port))
                )
                .await,
                Ok(Ok(_))
            )
        {
            return Err(Failure("engine startup timed out"));
        }
        eprintln!(
            "Arca engine still listening; extending readiness wait by up to {} ms",
            grace.as_millis()
        );
        readiness_probes(process, http, port, readiness, &mut stats).await
    })
    .await
    .unwrap_or(Err(Failure("engine startup timed out")))
}

#[derive(Default)]
struct ReadinessStats {
    timeouts: usize,
    transport_errors: usize,
    last_status: Option<reqwest::StatusCode>,
}

async fn readiness_probes(
    process: &EngineChild,
    http: &reqwest::Client,
    port: u16,
    readiness: &str,
    stats: &mut ReadinessStats,
) -> Result<()> {
    loop {
        if let Some(status) = process.status().await? {
            eprintln!("Arca engine exited before readiness: {status}");
            return Err(Failure("engine exited before readiness"));
        }
        let challenge = random_id();
        let proof = http
            .get(format!(
                "http://127.0.0.1:{port}/.well-known/t3/desktop-readiness?challenge={challenge}"
            ))
            .timeout(READINESS_PROBE_TIMEOUT)
            .send()
            .await;
        let body = match proof {
            Ok(response) => {
                stats.last_status = Some(response.status());
                if response.status().is_success() {
                    Some(response.text().await)
                } else {
                    None
                }
            }
            Err(error) => Some(Err(error)),
        };
        match body {
            Some(Ok(body)) => {
                let mut h = Hmac::<Sha256>::new_from_slice(readiness.as_bytes()).expect("HMAC key");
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
            Some(Err(error)) if error.is_timeout() => stats.timeouts += 1,
            Some(Err(_)) => stats.transport_errors += 1,
            None => {}
        }
        tokio::time::sleep(Duration::from_millis(35)).await;
    }
}
#[cfg(test)]
mod readiness_tests {
    use super::*;

    #[tokio::test]
    async fn readiness_timeout_keeps_the_listening_child() {
        let process = EngineChild::default();
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let dir = tempfile::tempdir().unwrap();
        let stall = dir.path().join("stall-readiness");
        fs::write(&stall, "").unwrap();
        let binary = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/idle-engine.py");
        let mut child = Command::new(binary);
        child.stdin(Stdio::piped()).kill_on_drop(true);
        let mut stdin = process.spawn(&mut child).await.unwrap();
        let envelope = json!({"port":port,"t3Home":dir.path().join("engine"),"desktopReadinessSecret":"test-secret"});
        stdin
            .write_all(format!("{envelope}\n").as_bytes())
            .await
            .unwrap();
        drop(stdin);

        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        // Wait for the test child to bind before timing the withheld HTTP proof.
        let pid = process.child.lock().await.as_ref().unwrap().id();
        tokio::time::timeout(Duration::from_secs(5), async {
            while tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_err()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let initial = Duration::from_millis(100);
        let grace = Duration::from_secs(5);
        let (result, ()) = tokio::join!(
            wait_for_readiness(&process, &http, port, "test-secret", initial, grace),
            async {
                tokio::time::sleep(initial * 4).await;
                fs::remove_file(stall).unwrap();
            },
        );
        result.unwrap();
        assert_eq!(process.child.lock().await.as_ref().unwrap().id(), pid);
        assert!(process.alive().await);
        process.stop().await.unwrap();
    }
}

/// Copies one engine output stream to the daemon's stderr line by line, cut to 2,000 characters.
fn forward_output(stream: Option<impl tokio::io::AsyncRead + Unpin + std::marker::Send + 'static>) {
    let Some(stream) = stream else { return };
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        let mut lines = tokio::io::BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            eprintln!("[engine] {}", line.chars().take(2000).collect::<String>());
        }
    });
}

pub(super) fn cli_path(home: &Path) -> std::ffi::OsString {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![home.join(".local/bin"), home.join(".npm-global/bin")];
    paths.extend(std::env::split_paths(&inherited));
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    std::env::join_paths(paths).unwrap_or(inherited)
}

/// The reply rule. The providers load the user's own memory files and hooks (HOME is passed
/// through). They can pin a reply language or a name, and they carry old project facts (a
/// retired framework, a past beta date). The chat follows the latest message and treats memory
/// as possibly stale background. No apostrophes: the Codex form sits inside a single-quoted
/// TOML string.
const LANGUAGE_RULE: &str = "Reply in the same language as the latest user message: English gets English, Korean gets Korean. This overrides any reply-language, honorific or name preference from memory files, hooks or earlier context. Do not address the user by a name or title they did not use in this chat. Treat memory files as background that may be out of date: mention a remembered fact only when the latest message is about it, never volunteer old plans, dates or tool and framework choices, and when facts conflict the newest one wins.";

// Both launch-argument forms quote this string. Keep the embedded schema free of quotes.
const CHOICE_RULE: &str = "When asking the user to choose among options or offering a concrete next step, end your reply with a fenced arca-choice block containing valid JSON. For several options use kind=choices, title (the question), and options (an array of objects with label, optional emoji icon, optional reply to send, and recommended=true on the preferred option). For a single next step use kind=action and label, with optional reply. Localize the title, labels and replies. Put any explanation before the block.";

// How a thread tells another one something; the daemon delivers the block. Same quoting rules.
const NOTE_RULE: &str = "Other Arca threads may work in the same project. A message can start with an arca-context block that Arca added: it is context, not the user. To send a short note or a result to another Arca thread, end your reply with a fenced arca-note block containing JSON with to (that thread title, or main for the Arca main chat) and text. Send one only when it helps the other thread or the user asked; never use a note to ask for irreversible actions.";

pub(super) fn language_args(driver: &str) -> String {
    match driver {
        "codex" => {
            format!("-c 'developer_instructions=\"{LANGUAGE_RULE} {CHOICE_RULE} {NOTE_RULE}\"'")
        }
        _ => format!("--append-system-prompt \"{LANGUAGE_RULE} {CHOICE_RULE} {NOTE_RULE}\""),
    }
}

/// The launch arguments someone added after Arca's rule, e.g. ` --chrome`. None when the
/// arguments do not start with an Arca rule (user-written arguments stay untouched).
pub(super) fn arca_extras<'a>(driver: &str, args: &'a str) -> Option<&'a str> {
    let (head, close) = match driver {
        "codex" => (
            "-c 'developer_instructions=\"Reply in the same language",
            "\"'",
        ),
        _ => ("--append-system-prompt \"Reply in the same language", "\""),
    };
    let rest = args.strip_prefix(head)?;
    // The rule text holds no quote, so the first closing quote ends it.
    let end = rest.find(close)? + close.len();
    Some(&rest[end..])
}

/// Adds the language rule to an instance whose launch arguments are unset or an earlier Arca
/// rule. Arguments someone wrote themselves stay untouched; ones added after the rule are kept.
fn ensure_language(settings: &mut Value) {
    for driver in ["codex", "claudeAgent"] {
        let instance = &mut settings["providerInstances"][driver];
        if instance.is_null() {
            *instance = json!({"driver":driver});
        }
        let current = instance["config"]["launchArgs"].as_str().unwrap_or("");
        if current.trim().is_empty() {
            instance["config"]["launchArgs"] = json!(language_args(driver));
        } else if let Some(extras) = arca_extras(driver, current) {
            instance["config"]["launchArgs"] = json!(format!("{}{extras}", language_args(driver)));
        } else if current.contains("Reply in the same language") {
            instance["config"]["launchArgs"] = json!(language_args(driver));
        }
    }
}

fn seed_settings(dir: &Path, home: &Path) -> Result<()> {
    let path = dir.join("userdata/settings.json");
    let mut settings = if path.exists() {
        let mut settings: Value = serde_json::from_slice(&fs::read(&path)?)
            .map_err(|_| Failure("invalid engine settings"))?;
        // Migrate the previous Arca seed. Other launch arguments are user choices.
        if settings["providerInstances"]["codex"]["config"]["launchArgs"]
            == "-c model_provider=openai -c forced_login_method=chatgpt"
        {
            if let Some(config) = settings["providerInstances"]["codex"]["config"].as_object_mut() {
                config.remove("launchArgs");
            }
            if settings["providerInstances"]["claudeAgent"]
                == json!({"driver":"claudeAgent","enabled":false})
            {
                settings["providerInstances"]["claudeAgent"]["enabled"] = json!(true);
            }
        }
        settings
    } else {
        json!({"providerInstances":{"codex":{"driver":"codex","config":{"setupMode":"existing"}}},
            "continueThreadsAfterServerUpdate":true,"autoResumeLimitedThreads":false})
    };
    // Threads carry on after an update by default (Settings can turn it off). Profiles seeded
    // before that default get it once; a later choice is never overwritten.
    let marker = dir.join("userdata/arca-seed-v2");
    let first_v2 = !marker.exists();
    if first_v2 {
        settings["continueThreadsAfterServerUpdate"] = json!(true);
    }
    ensure_language(&mut settings);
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
    if first_v2 {
        fs::write(marker, "")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_memory_rule_reaches_both_providers_and_replaces_the_earlier_rule() {
        let mut settings = json!({"providerInstances":{
            "codex":{"driver":"codex","config":{"launchArgs":"-c 'developer_instructions=\"Reply in the same language old\"'"}},
            "claudeAgent":{"driver":"claudeAgent","config":{"launchArgs":"--append-system-prompt \"Reply in the same language old\""}}}});
        ensure_language(&mut settings);
        for driver in ["codex", "claudeAgent"] {
            let args = settings["providerInstances"][driver]["config"]["launchArgs"]
                .as_str()
                .unwrap();
            assert!(args.contains("may be out of date"), "{driver}: {args}");
            assert!(args.contains("newest one wins"), "{driver}: {args}");
            assert!(
                args.contains("fenced arca-choice block"),
                "{driver}: {args}"
            );
        }
    }

    #[test]
    fn arguments_added_after_the_rule_survive_a_restart() {
        for driver in ["codex", "claudeAgent"] {
            let args = format!("{} --chrome", language_args(driver));
            assert_eq!(arca_extras(driver, &args), Some(" --chrome"), "{driver}");
            assert_eq!(arca_extras(driver, &language_args(driver)), Some(""));
            let mut settings = json!({"providerInstances":{driver:{"driver":driver,"config":{"launchArgs":args}}}});
            ensure_language(&mut settings);
            assert_eq!(
                settings["providerInstances"][driver]["config"]["launchArgs"],
                json!(format!("{} --chrome", language_args(driver)))
            );
        }
        assert_eq!(arca_extras("claudeAgent", "--model opus"), None);
    }

    #[test]
    fn threads_continue_after_an_update_unless_the_user_turned_it_off() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("userdata")).unwrap();
        let path = dir.path().join("userdata/settings.json");
        // A profile seeded before the default changed.
        fs::write(
            &path,
            r#"{"providerInstances":{},"continueThreadsAfterServerUpdate":false}"#,
        )
        .unwrap();
        seed_settings(dir.path(), home.path()).unwrap();
        let read = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(read()["continueThreadsAfterServerUpdate"], true);
        // The user turns it off in Settings; the next start keeps their choice.
        let mut settings = read();
        settings["continueThreadsAfterServerUpdate"] = json!(false);
        fs::write(&path, settings.to_string()).unwrap();
        seed_settings(dir.path(), home.path()).unwrap();
        assert_eq!(read()["continueThreadsAfterServerUpdate"], false);
        // A new profile starts on.
        let fresh = tempfile::tempdir().unwrap();
        fs::create_dir_all(fresh.path().join("userdata")).unwrap();
        seed_settings(fresh.path(), home.path()).unwrap();
        let fresh_settings: Value =
            serde_json::from_slice(&fs::read(fresh.path().join("userdata/settings.json")).unwrap())
                .unwrap();
        assert_eq!(fresh_settings["continueThreadsAfterServerUpdate"], true);
    }

    #[test]
    fn language_rule_fills_unset_and_keeps_user_launch_args() {
        let mut settings = json!({"providerInstances":{
            "codex":{"driver":"codex","config":{"setupMode":"existing"}},
            "claudeAgent":{"driver":"claudeAgent","config":{"launchArgs":"--model opus"}}}});
        ensure_language(&mut settings);
        let codex = settings["providerInstances"]["codex"]["config"]["launchArgs"]
            .as_str()
            .unwrap();
        assert!(codex.starts_with("-c 'developer_instructions=\""));
        assert!(!LANGUAGE_RULE.contains('\''));
        assert!(!NOTE_RULE.contains(['\'', '"']));
        assert_eq!(
            settings["providerInstances"]["claudeAgent"]["config"]["launchArgs"],
            "--model opus"
        );
        // An earlier Arca rule is replaced; a missing instance is created.
        let mut fresh = json!({"providerInstances":{"codex":{"driver":"codex","config":{"launchArgs":"-c 'developer_instructions=\"Reply in the same language old\"'"}}}});
        ensure_language(&mut fresh);
        assert_eq!(
            fresh["providerInstances"]["codex"]["config"]["launchArgs"],
            language_args("codex")
        );
        assert!(
            fresh["providerInstances"]["claudeAgent"]["config"]["launchArgs"]
                .as_str()
                .unwrap()
                .starts_with("--append-system-prompt")
        );
    }
}
