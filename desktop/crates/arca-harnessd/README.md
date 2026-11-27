# arca-harnessd

The per-user Harness v3 service (docs/architecture/v3/ARCHITECTURE.md section 1): one
process per macOS user or host, serving a peer-filtered Unix socket, with its own SQLite
WAL database.

## Configuration

`arca-harnessd --config <path>` reads a strict JSON file. Unknown keys are rejected.

```json
{
  "databasePath": "/Users/name/Library/Application Support/Arca/harnessd/harness.db",
  "issuer": "https://arca.example",
  "socketPath": "/Users/name/Library/Application Support/Arca/Harness/harness.sock",
  "userId": "the-arca-user-id",
  "t3": {
    "url": "ws://127.0.0.1:4734",
    "auth": {
      "type": "bearer",
      "secretFile": "/Users/name/Library/Application Support/Arca/harnessd/t3-token"
    },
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
      "baseRef": "main",
      "testCommands": ["cargo test"]
    }
  ]
}
```

- `issuer` is the canonical origin of the Arca deployment that issued `userId`; local
  clients verify it through `GET /v3/identity`.
- `socketPath` defaults to the user home joined with the contract's per-user socket path
  (`Library/Application Support/Arca/Harness/harness.sock`) and must be absolute. The
  daemon creates the parent directory with mode 0700 when missing, refuses directories
  with another owner, wider modes or symlinks anywhere on the path, and removes an existing
  socket file only when it is a stale socket owned by the running user that refuses
  connections. A live harness on the same path makes startup fail.
- `databasePath`, `issuer`, `userId`, `projects` and `t3` are required. Every `repoPath`
  must be absolute and exist. Unknown keys are rejected at every level.
- `t3.backendInstance` must stay stable across restarts against one `t3.stateDir` (the core
  deduplicates adapter updates per instance). `t3.stateDir` must be absolute; the adapter
  creates it and keeps its ledger (`registry.json`) there.
- While `t3` is configured, every project must carry `t3ProjectId`, `model`,
  `runtimeMode` and `baseRef`. `runtimeMode` must be `approval-required` (the adapter
  launches no other mode). `baseRef` is a non-empty ref in the repository; authorization
  resolves it to the commit it names at intake time (`git rev-parse` in the repository,
  no network) and pins that commit for the run, so a moving branch cannot change an
  accepted run's base. `testCommands` defaults to empty. When `t3` is `null`, projects
  must not carry any t3 field, and the daemon refuses to start: there is no orchestrator
  without T3.
- The T3 auth token is not stored in this file. Without `t3.auth.secretFile` it is read
  from the macOS Keychain, service `com.thezone.arca.harnessd.t3`, account = `userId`
  (created when missing). With `t3.auth.secretFile` it is read from that file instead:
  the path must be absolute, name no symlinks, exist, and be a regular file owned by the
  running user with mode 0600 (checked at startup). The file's trimmed content is sent as
  the configured auth type.

## Local access

There is no local bearer secret. Clients connect to the Unix socket as the same macOS
user; the server accepts only peers whose peer credential uid equals its own effective uid
and attributes every request to the configured user. `GET /v3/identity` returns
`{"issuer": ..., "userId": ...}` so a client can refuse a Harness provisioned for another
account.

The T3 adapter is under review; policy blockers (unknown request targets were allowed)
are being fixed. Do not connect this daemon to a real T3 installation until the adapter
review passes. Tests use an in-process fake T3 server only.

## Running

```sh
cargo run -p arca-harnessd -- --config /path/to/harnessd.json
```

A second daemon started against the same config refuses before it opens or recovers the
database: only one harness may serve a socket path. Independently of that socket check,
the daemon takes an exclusive advisory lock before it opens the database and holds it for
its lifetime, so two processes can never open the database for writing even if the socket
check races. The lock file is `<databasePath>.lock` named from the canonical database
path: an aliased configured directory locks the same file as the real one, and a
symlinked database file is refused. On shutdown the daemon drains the outbox, waits for
the adapter followers, and terminates the delivery worker before the lock is released.

Startup lines go to stderr. The daemon spawns the core's delivery worker after open:
dispatch, messages, stops and approval resolutions are delivered from the outbox,
independent of any API request. External actions (the approved git push and draft pull
request) are not enabled in this build: the executor rejects every action with
"external actions are not enabled in this build".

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
