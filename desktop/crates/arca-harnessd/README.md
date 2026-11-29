# arca-harnessd

The per-user Harness v3 service (docs/architecture/v3/ARCHITECTURE.md section 1, PR #82):
one process per macOS user or host, serving a peer-filtered Unix socket and, when
configured, the loopback TCP endpoint on port 4733, with its own SQLite WAL database.

## Endpoints

- **Unix socket** (always served): the per-user socket of the shared Harness v3 contract.
  A client connects as the same macOS user; the server accepts only peers whose peer
  credential uid equals its own effective uid, attributes every request to the configured
  user, and needs no token. `GET /v3/identity` reports the provisioned identity.
- **Loopback TCP** (opt-in through the `tcp` section): the same v3 router and the same
  core behind one admission gate, following docs/architecture/v3 (PR #82) for local
  clients such as the Mac app. Every request other than a proof challenge needs
  `Authorization: Bearer <caller secret>`; the comparison runs in constant time, and a
  missing or wrong token gets 401 with the shared JSON error body before the request
  reaches the core. The caller secret is per user: from `auth.callerSecretFile` when
  configured, otherwise from the login Keychain (service
  `com.thezone.arca.harnessd.caller`, account = the configured user id, created with 32
  random bytes encoded as base64url on first run). The TCP endpoint and the socket see
  the same runs: a run created over one endpoint is visible over the other.

### Client address

Clients must use the literal `127.0.0.1` as the host, never `localhost`: a name can
resolve to either loopback family or to a proxy, and the endpoint contract is the
literal address.

### One user per host

The TCP endpoint serves one macOS user per host. A second user on the same machine must
configure a different port through `tcp.listen` or leave `tcp` unset and use the
per-user socket; two daemons cannot share one port.

### Server proof handshake (before the client sends the bearer)

A client that holds the caller secret can prove it is talking to this daemon before it
sends the secret:

1. Generate a random nonce of 16 to 64 bytes and send it as the `challenge` query
   parameter, encoded as hex or base64url. Hex is used when every character is a hex
   digit and the length is even; anything else is decoded as base64url.
2. `GET /v3/identity?challenge=<nonce>` with **no** Authorization header answers 200
   with exactly `{"proof": "<hex>"}`, where `proof` is the hex encoding of
   HMAC-SHA256 keyed with the caller secret over the ASCII string
   `"harnessd-server"` concatenated with the challenge exactly as it was sent. The
   response carries no issuer and no user id.
3. Verify the proof with `arca_harnessd::verify_server_proof(secret, nonce, proof)`
   (constant time; the same check fits any HMAC-SHA256 implementation, for example
   CryptoKit in the Swift client). A wrong proof means the endpoint is not this
   daemon's: refuse to connect.
4. Only then send `Authorization: Bearer <caller secret>` on the API routes. A proof
   is never accepted as authentication, and a challenge on any other route is ignored
   by the gate. `GET /v3/identity` without a challenge still requires the bearer and
   returns the issuer and user id.

## Configuration

`arca-harnessd --config <path>` reads a strict JSON file. Unknown keys are rejected.

```json
{
  "databasePath": "/Users/name/Library/Application Support/Arca/harnessd/harness.db",
  "issuer": "https://arca.example",
  "socketPath": "/Users/name/Library/Application Support/Arca/Harness/harness.sock",
  "userId": "the-arca-user-id",
  "auth": {
    "callerSecretFile": "/Users/name/Library/Application Support/Arca/harnessd/caller-secret"
  },
  "tcp": {
    "listen": "127.0.0.1:4733"
  },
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

- `tcp` configures the loopback TCP endpoint of docs/architecture/v3. It is opt-in:
  absent or `"tcp": null` serves the Unix socket only. `tcp.listen` defaults to
  `127.0.0.1:4733`; only loopback addresses (127.0.0.0/8 or ::1) are accepted, anything
  else is refused at startup. When the address cannot be bound because another process
  or another user's daemon owns the port, startup fails with an error naming the
  address, and nothing is opened on the database: the startup order is the socket
  location check, the TCP bind, then the database lock.
- `auth.callerSecretFile` holds the TCP caller secret as an alternative to the Keychain
  item: the path must be absolute, name no symlinks, exist, and be a regular file owned
  by the running user with mode 0600 (the same validation as `t3.auth.secretFile`).
  Without it, the secret comes from the Keychain and is created on first run.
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

The Unix socket needs no token: clients connect as the same macOS user, and the server
accepts only peers whose peer credential uid equals its own effective uid. The TCP
endpoint authenticates every request with the caller secret instead. On both endpoints
`GET /v3/identity` returns `{"issuer": ..., "userId": ...}` so a client can refuse a
Harness provisioned for another account.

Shutdown is ordered and shared by both endpoints: both listeners stop accepting first,
then the admission gate closes, the in-flight mutations settle, the outbox drains, the
delivery worker is joined, and the adapter followers confirm they stopped, all under one
deadline; past the deadline the process exits without releasing the database lock.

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
