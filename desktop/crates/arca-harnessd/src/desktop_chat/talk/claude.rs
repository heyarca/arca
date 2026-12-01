use super::*;
use std::path::{Path, PathBuf};

pub(super) const PROMPT: &str = "You are Arca's voice. Start every answer with S: followed by a short spoken reply in the user's language. For an actual request to inspect or change a project, run commands, code or commit, output only W. For quotes, repetition, hypothetical requests and conceptual questions use S:. You have no tools. Never claim to have performed work.";

#[derive(Clone, PartialEq)]
pub(super) struct Route {
    pub instance: String,
    pub model: String,
    binary: PathBuf,
    config_dir: Option<PathBuf>,
}

fn expand(path: &str) -> Option<PathBuf> {
    if let Some(relative) = path.strip_prefix("~/") {
        return std::env::home_dir().map(|home| home.join(relative));
    }
    Some(PathBuf::from(path))
}

impl Route {
    pub fn from_provider(p: &Value, instances: &Value) -> Option<Self> {
        if p["driver"] != "claudeAgent"
            || !picker::can_run(p)
            || !picker::subscription(p)
            || p["auth"]["claudeSubscriptionRoute"] != "subscription"
        {
            return None;
        }
        let instance = p["instanceId"].as_str()?;
        let settings = &instances[instance];
        // Secret-reference environments can only be resolved inside the engine.
        // Never guess a different identity for a provider with an override.
        if settings["environment"]
            .as_array()
            .is_some_and(|vars| !vars.is_empty())
        {
            return None;
        }
        let cfg = &settings["config"];
        let model = p["models"]
            .as_array()?
            .iter()
            .filter(|m| m["isCustom"] != true)
            .filter_map(|m| m["slug"].as_str())
            .find(|s| *s == "haiku" || s.starts_with("claude-haiku-"))?;
        let binary = expand(
            cfg["binaryPath"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("claude"),
        )?;
        if binary.components().count() > 1 && !binary.is_absolute() {
            return None;
        }
        let config_dir = match cfg["homePath"].as_str().filter(|s| !s.is_empty()) {
            Some(s) => Some(expand(s).filter(|p| p.is_absolute())?),
            None => None,
        };
        Some(Self {
            instance: instance.into(),
            model: model.into(),
            binary,
            config_dir,
        })
    }

    pub async fn open(&self, state: &Path, prompt: &str, warm: bool) -> Result<Voice> {
        let dir = tempfile::Builder::new().prefix("talk-").tempdir_in(state)?;
        let mut cmd = Command::new(&self.binary);
        cmd.current_dir(dir.path()).env_clear();
        let home = std::env::home_dir().ok_or(Failure("missing home"))?;
        cmd.env("HOME", &home).env("PATH", engine::cli_path(&home));
        for key in [
            "TMPDIR",
            "LANG",
            "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        if let Some(dir) = &self.config_dir {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        cmd.env("ANTHROPIC_BASE_URL", "https://api.anthropic.com")
            .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
            .env("CLAUDE_CODE_AUTO_CONNECT_IDE", "0")
            .env("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("MAX_THINKING_TOKENS", "0")
            .args(["--print", "--input-format", "stream-json", "--output-format", "stream-json",
                "--verbose", "--include-partial-messages", "--tools=", "--disallowedTools=*",
                "--permission-mode=dontAsk", "--strict-mcp-config", "--disable-slash-commands",
                "--setting-sources", "", "--settings",
                r#"{"disableAllHooks":true,"env":{"ANTHROPIC_BASE_URL":"https://api.anthropic.com"}}"#,
                "--no-session-persistence", "--model", &self.model, "--system-prompt", prompt]);
        let mut voice = spawn(cmd, Some(dir))?;
        let account = control(&mut voice, "initialize").await?;
        if !subscription(&account["account"]) {
            return Err(Failure("voice subscription unavailable"));
        }
        let settings = control(&mut voice, "get_settings").await?;
        if settings["effective"]["env"]["ANTHROPIC_BASE_URL"] != "https://api.anthropic.com"
            || settings["effective"]["disableAllHooks"] != true
        {
            return Err(Failure("voice settings unavailable"));
        }
        if !control(&mut voice, "mcp_status").await?["mcpServers"]
            .as_array()
            .is_some_and(Vec::is_empty)
        {
            return Err(Failure("voice tools must be disabled"));
        }
        if warm {
            send_user(&mut voice, "Say OK.").await?;
            if read_answer(&mut voice, true, None).await? {
                return Err(Failure("invalid voice warmup"));
            }
        }
        Ok(voice)
    }
}

fn subscription(account: &Value) -> bool {
    let field = |key: &str| account[key].as_str().unwrap_or("").to_ascii_lowercase();
    let source = field("tokenSource").replace(['_', '-', '.'], "");
    account["apiProvider"] == "firstParty"
        && matches!(
            source.as_str(),
            "oauth" | "oauthtoken" | "claudeai" | "claudecodeoauthtoken"
        )
        && matches!(field("apiKeySource").as_str(), "" | "none")
        && matches!(
            field("subscriptionType").as_str(),
            "pro"
                | "max"
                | "max5"
                | "max20"
                | "team"
                | "enterprise"
                | "claude_pro_subscription"
                | "claude_max_subscription"
                | "claude_max_5x_subscription"
                | "claude_max_20x_subscription"
                | "claude_team_subscription"
                | "claude_enterprise_subscription"
        )
}

async fn control(voice: &mut Voice, op: &str) -> Result<Value> {
    voice
        .write(json!({"type":"control_request","request_id":op,"request":{"subtype":op}}))
        .await?;
    loop {
        let frame = voice.read().await?;
        if frame["type"] == "system" {
            continue;
        }
        let r = &frame["response"];
        if frame["type"] == "control_response" && r["request_id"] == op && r["subtype"] == "success"
        {
            return Ok(r["response"].clone());
        }
        return Err(Failure("voice session initialization failed"));
    }
}

async fn send_user(voice: &mut Voice, text: &str) -> Result<()> {
    voice.write(json!({"type":"user","message":{"role":"user","content":text},"parent_tool_use_id":null,"client_composed":true})).await
}

pub(super) async fn answer(voice: &mut Voice, text: &str, route: bool, tx: &Events) -> Result<()> {
    send_user(voice, text).await?;
    let work = read_answer(voice, route, Some(tx)).await?;
    emit(tx, if work { "work" } else { "done" }, Value::Null).await
}

// Consume the routing prefix before emitting anything audible. Only a complete,
// successful result with the exact work decision can dispatch project work.
async fn read_answer(voice: &mut Voice, routed: bool, tx: Option<&Events>) -> Result<bool> {
    let mut raw = String::new();
    let mut emitted = 0;
    loop {
        let frame = voice.read().await?;
        let event = &frame["event"];
        let done = frame["type"] == "result";
        if done {
            let result = frame["result"]
                .as_str()
                .ok_or(Failure("missing voice result"))?;
            if frame["subtype"] != "success"
                || frame["is_error"] != false
                || !result.starts_with(&raw)
            {
                return Err(Failure("voice turn failed"));
            }
            raw.push_str(&result[raw.len()..]);
        } else if frame["type"] == "stream_event"
            && event["type"] == "content_block_delta"
            && event["delta"]["type"] == "text_delta"
        {
            raw.push_str(
                event["delta"]["text"]
                    .as_str()
                    .ok_or(Failure("invalid voice delta"))?,
            );
        } else if frame["type"] == "system"
            && frame["subtype"] == "init"
            && (!frame["tools"].as_array().is_some_and(Vec::is_empty)
                || !frame["mcp_servers"].as_array().is_some_and(Vec::is_empty))
        {
            return Err(Failure("voice tools must be disabled"));
        } else if frame["type"] == "control_request"
            || (event["type"] == "content_block_start" && event["content_block"]["type"] != "text")
        {
            return Err(Failure("unexpected voice content"));
        } else {
            continue;
        }
        if raw.len() > 32 * 1024 {
            return Err(Failure("voice reply too long"));
        }
        let speech = if routed {
            raw.trim_start().strip_prefix("S:")
        } else {
            Some(raw.as_str())
        };
        if let Some(speech) = speech {
            if let Some(tx) = tx
                && speech.len() > emitted
            {
                emit(tx, "text", json!(&speech[emitted..])).await?;
            }
            emitted = speech.len();
            if done && !speech.trim().is_empty() {
                return Ok(false);
            }
        }
        if done {
            return if routed && raw.trim() == "W" {
                Ok(true)
            } else {
                Err(Failure("invalid voice decision"))
            };
        }
    }
}
