# arca-harnessd

The per-user Harness v3 service (docs/architecture/v3/ARCHITECTURE.md section 1): one
process per macOS user or host, loopback only, with its own SQLite WAL database.

## Configuration

`arca-harnessd --config <path>` reads a strict JSON file. Unknown keys are rejected.

```json
{
  "databasePath": "/Users/name/Library/Application Support/Arca/harnessd/harness.db",
  "bind": "127.0.0.1:4733",
  "userId": "the-arca-user-id",
  "t3": {
    "url": "ws://127.0.0.1:4734",
    "auth": { "type": "bearer" },
    "backendInstance": "t3-hostname-or-installation-id",
    "stateDir": "/Users/name/Library/Application Support/Arca/harnessd/t3-state"
  },
  "projects": [
    {
      "id": "arca-app",
      "repoPath": "/Users/name/src/arca-app",
      "t3ProjectId": "t3-project-id",
      "model": { "instanceId": "codex-default", "model": "gpt-6.2" },
      "runtimeMode": "approval-required",
      "testCommands": ["cargo test"]
    }
  ]
}
```

- `bind` defaults to `127.0.0.1:4733` and must be a loopback address.
- `databasePath`, `userId`, `projects` and `t3` are required. Every `repoPath` must be
  absolute and exist. Unknown keys are rejected at every level.
- `t3.backendInstance` must stay stable across restarts against one `t3.stateDir` (the core
  deduplicates adapter updates per instance). `t3.stateDir` must be absolute; the adapter
  creates it and keeps its ledger (`registry.json`) there.
- While `t3` is configured, every project must carry `t3ProjectId`, `model` and
  `runtimeMode` (kebab case: `approval-required`, `auto-accept-edits`, `auto`,
  `full-access`); `testCommands` defaults to empty. When `t3` is `null`, projects must not
  carry any t3 field, and the daemon refuses to start: there is no orchestrator without T3.
- The T3 auth secret is not in the file: it is read from the macOS Keychain, service
  `com.thezone.arca.harnessd.t3`, account = `userId` (created when missing), and sent as
  the configured auth type.

The T3 adapter is under review; policy blockers (unknown request targets were
allowed) are being fixed. Do not connect this daemon to a real T3 installation
until the adapter review passes. Tests use an in-process fake T3 server only.

## Local caller secret

On start the daemon reads the Keychain item with service `com.thezone.arca.harnessd` and
account = `userId`; if it is missing, a random 32-byte base64url value is created there.
Local callers (the desktop app, running as the same macOS user) send
`Authorization: Bearer <secret>`; the daemon compares in constant time. The secret never
appears in logs, errors or Debug output.

## Running

```sh
cargo run -p arca-harnessd -- --config /path/to/harnessd.json
```

Startup lines go to stderr. The daemon spawns the core's delivery worker after open:
dispatch, messages, stops and approval resolutions are delivered from the outbox,
independent of any API request. SIGTERM and SIGINT stop the accept loop and let in-flight
requests finish. External actions (the approved git push and draft pull request) are not
enabled in this build: the executor rejects every action with
"external actions are not enabled in this build". Until the `arca-harness-t3` adapter is
wired, startup fails with "the t3 adapter is not built".

## launchd LaunchAgent (documentation only)

`~/Library/LaunchAgents/io.arca.harnessd.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>io.arca.harnessd</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/bin/arca-harnessd</string>
    <string>--config</string>
    <string>/Users/name/Library/Application Support/Arca/harnessd/config.json</string>
  </array>
  <key>KeepAlive</key>
  <true/>
  <key>StandardErrorPath</key>
  <string>/Users/name/Library/Logs/Arca/harnessd.log</string>
  <key>StandardOutPath</key>
  <string>/Users/name/Library/Logs/Arca/harnessd.log</string>
</dict>
</plist>
```

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/io.arca.harnessd.plist
```
