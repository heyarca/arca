# Arca Max runner

This service acknowledges messages and answers `/status` and `/status <project-id>` using the paired account's relay metadata. It does not start programs or models in response to relay messages. It does not access local projects, ledgers or artifacts, or send notifications. Run and approve local work in a trusted interactive session instead. A Slack approval, an `approved` field, or a voice/chat message is not local permission. This Max relay is separate from the native companion's Mac handoff.

Before enabling any runner, confirm which machine and pairing already serve the account. The older runner in the historical Max acceptance reports is not upgraded by a web deployment. Do not leave an older work-capable runner subscribed to the same feed. Do not reuse the unscoped legacy cursor: this version starts at the end of the existing feed when first paired with an HTTPS relay origin and token. Existing events stay in the relay; historical commands are not replayed. Later replies retry with stable idempotency keys. Permanent relay rejection stops processing rather than silently skipping a message.

For an operator who has already paired the device, this prints a launchd configuration without installing or starting anything:

```sh
node services/arca-runner/launchd/render.mjs > /tmp/app.heyarca.max.runner.plist
plutil -lint /tmp/app.heyarca.max.runner.plist
```

Render as the intended Mac user with Node 22.15 or later, from the checkout that will remain installed. This uses the running Node path, the checked-out entrypoint, and the invoking user's Library/Logs path. Do not load the `.plist.in` template. Review the generated paths, pairing and intended HTTPS relay before any installation.

Remote work remains unavailable until the relay can verify an owner decision bound to the exact operation and destination, route it to one authorized execution owner with replay protection and cancellation, and run it in an isolated environment with limited filesystem and network access. Publication needs separate review of the exact repository, commit, and paths for the intended audience; a generated commit alone is not consent to publish. `approvedArtifactEvents` is an offline validator for that boundary, not a shipping export route. `scripts/max-spike/direct.sh` prepares a worktree and `scripts/max-spike/orca.sh` watches an existing worktree's HEAD. Neither script submits an agent prompt.
