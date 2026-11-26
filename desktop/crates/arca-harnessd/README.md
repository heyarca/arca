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
    "url": "ws://127.0.0.1:4734/ws",
    "auth": { "type": "bearer" }
  },
  "projects": [
    { "id": "arca-app", "repoPath": "/Users/name/src/arca-app" }
  ],
  "cursorsDir": "/Users/name/Library/Application Support/Arca/harnessd/cursors"
}
```

- `bind` defaults to `127.0.0.1:4733` and must be a loopback address.
- `databasePath`, `userId`, `projects` and `cursorsDir` are required. Every `repoPath` must
  be absolute and exist.
- `t3` is either `null` or the orchestrator connection shown above. The daemon refuses to
  start without a configured orchestrator; there is no fake orchestrator in production.
  The T3 auth secret is not in the file: it is read from the macOS Keychain, service
  `com.thezone.arca.harnessd.t3`, account = `userId` (created when missing).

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
