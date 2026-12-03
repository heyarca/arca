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

    pub async fn stop(mut self) -> Result<()> {
        if self.alive()
            && let Some(pid) = self.child.id()
        {
            // The child is still owned and unreaped, so the pid cannot be reused here.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
        match tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await {
            Ok(waited) => {
                waited?;
            }
            Err(_) => self.child.kill().await?,
        }
        Ok(())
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
            .kill_on_drop(true);
        // The engine's own output goes to engine.log so a stuck sign-in or update can be diagnosed.
        let (out, err) = engine_log(state);
        cmd.stdout(out).stderr(err);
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
const LOG_LIMIT: u64 = 5 * 1024 * 1024;

/// Where logs go: the shell's `ARCA_LOG_DIR` (so Settings opens one folder), else the profile.
pub(super) fn log_dir(state: &Path) -> PathBuf {
    std::env::var_os("ARCA_LOG_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| state.join("logs"))
}

/// Opens `name` for appending (owner-only). A log past 5 MiB moves to `name.1` first, so two
/// generations stay on disk at most.
pub(super) fn open_log(dir: &Path, name: &str) -> std::io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let path = dir.join(name);
    if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        fs::rename(&path, dir.join(format!("{name}.1")))?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    writeln!(file, "--- start (unix {secs}) ---")?;
    Ok(file)
}

/// stdout and stderr of the engine; a log that cannot be opened must not stop the engine.
fn engine_log(state: &Path) -> (Stdio, Stdio) {
    match open_log(&log_dir(state), "engine.log").and_then(|f| Ok((f.try_clone()?, f))) {
        Ok((a, b)) => (a.into(), b.into()),
        Err(_) => (Stdio::null(), Stdio::null()),
    }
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

pub(super) fn language_args(driver: &str) -> String {
    match driver {
        "codex" => format!("-c 'developer_instructions=\"{LANGUAGE_RULE} {CHOICE_RULE}\"'"),
        _ => format!("--append-system-prompt \"{LANGUAGE_RULE} {CHOICE_RULE}\""),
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
    fn engine_log_is_private_appended_and_rotated_when_large() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        drop(open_log(&logs, "engine.log").unwrap());
        let path = logs.join("engine.log");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::write(&path, vec![b'x'; (LOG_LIMIT + 1) as usize]).unwrap();
        drop(open_log(&logs, "engine.log").unwrap());
        assert!(fs::metadata(logs.join("engine.log.1")).unwrap().len() > LOG_LIMIT);
        assert!(fs::metadata(&path).unwrap().len() < 100);
        // Appending keeps the earlier run's lines.
        drop(open_log(&logs, "engine.log").unwrap());
        assert_eq!(
            fs::read_to_string(&path)
                .unwrap()
                .matches("--- start")
                .count(),
            2
        );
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
