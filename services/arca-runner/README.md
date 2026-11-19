# Arca Max runner

This service acknowledges messages and answers `/status` and `/status <project-id>` using the paired account's relay metadata. It does not start programs or models in response to relay messages. It does not access local projects, ledgers or artifacts, or send notifications. Run and approve local work in a trusted interactive session instead. A Slack approval, an `approved` field, or a voice/chat message is not local permission. This Max relay is separate from the native companion's Mac handoff.

Before enabling any runner, confirm which machine and pairing serve the account. A web deployment does not update an older Mac agent or Slack bridge. Keep older work-capable runners offline while updating the relay; an old runner pointed at an old relay is not protected by these checks.

The runner needs **two different credentials**. In the intended Mac user's login Keychain, use service `arca-max`, account `runner` for the paired device bearer token, and service `arca-max`, account `runner-proof` for the independent runner proof. The proof is 32 random bytes encoded as unpadded base64url. Only an administrator can provision the paired device's `max_runners.credential_hash`. Store the lowercase hexadecimal SHA-256 of the raw 32 bytes, not of the base64url text. The plaintext proof belongs only in the local Keychain. Do not put it in shell history, logs, a plist, the app's general device-token slot, or a repo. Keep the runner unprovisioned and offline until all relay instances enforce the independent proof, the stored claim revision, and scoped event writes. No old single-token fallback exists.

On first pairing or a claim change, the authenticated discovery response supplies a new opaque scope and a current feed baseline. Historical messages are not replayed. The runner sends `x-arca-max-runner: 1` as a protocol marker and the independent proof in `x-arca-max-runner-proof`. It sends `x-arca-max-scope` on every page, reply, and heartbeat after discovery; the server must echo that scope before the runner uses the response. Neither the proof nor the scope belongs in logs. A stale scope discards the old history and pending replies before rediscovery. A revoked proof or invalid relay response stops the process rather than sending an unscoped request. Confirm the current pairing and server-side records before retrying.

For an operator who has already paired the device, this prints a launchd configuration without installing or starting anything:

```sh
node services/arca-runner/launchd/render.mjs > /tmp/app.heyarca.max.runner.plist
plutil -lint /tmp/app.heyarca.max.runner.plist
```

Render as the intended Mac user with Node 22.15 or later, from the checkout that will remain installed. This uses the running Node path, the checked-out entrypoint, and the invoking user's Library/Logs path. Do not load the `.plist.in` template. Review the generated paths, pairing and intended HTTPS relay before any installation.

Remote work remains unavailable until the relay can verify an owner decision bound to the exact operation and destination, route it to one authorized execution owner with replay protection and cancellation, and run it in an isolated environment with limited filesystem and network access. Publication needs separate review of the exact repository, commit, and paths for the intended audience; a generated commit alone is not consent to publish. `approvedArtifactEvents` is an offline validator for that boundary, not a shipping export route. `scripts/max-spike/direct.sh` prepares a worktree and `scripts/max-spike/orca.sh` watches an existing worktree's HEAD. Neither script submits an agent prompt.
