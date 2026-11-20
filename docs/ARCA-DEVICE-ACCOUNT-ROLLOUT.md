# ARCA device account and Max rollout

**Now mailbox and enrollment storage:** Apply forward migrations `0010_cloud_enrollments.sql` and `0014_private_service_tables.sql` before deploying handlers that use them. HTTP requests no longer create tables. The server needs read/write access through the table owner or a vetted service-only role; the tables must have RLS enabled and no client read policies or broad public grants. Verify any pre-existing policies/grants for existing tables before exposing them through a data API. The single-owner mailbox requires exactly one explicit owner. Its push credential only writes; its separate wallpaper key only reads the PNG. Neither reads private card JSON, which requires the linked owner's device. No migration or permission change is executed by this document.

An install grant can authorize a capped model/transcription call. It cannot authorize private Brain, Connect, or Composio data. Apple sign-in requires a verified device and a fresh, single-use challenge. Max relay authorization requires a verified device token with a current account claim.

## Database before server

The Drizzle journal still ends at `0008_people`; it does not include the manual Max (`0009`) and cloud enrollment (`0010`) migrations from the incoming branch. Do not use `drizzle-kit migrate` to apply these manual migrations, generate against the stale snapshot, or edit the journal to claim these ran. Have the database operator check the destination and the applied schema before using a migration connection. Keep a backup and apply unapplied manual files once:

```sh
# Only if Max is not already installed and the base account schema exists:
psql -X --set ON_ERROR_STOP=1 --single-transaction --file drizzle/0009_arca_max.sql
# Only if the incoming release's cloud enrollment schema is not already present:
psql -X --set ON_ERROR_STOP=1 --single-transaction --file drizzle/0010_cloud_enrollments.sql
# Apply after 0009; normal Max event and heartbeat shapes are unchanged:
psql -X --set ON_ERROR_STOP=1 --single-transaction --file drizzle/0011_max_project_keys.sql
# Apply before the challenged Apple sign-in server:
psql -X --set ON_ERROR_STOP=1 --single-transaction --file drizzle/0012_apple_sign_in_challenges.sql
# Apply with Max already installed, before any new server using the runner boundary:
psql -X --set ON_ERROR_STOP=1 --single-transaction --file drizzle/0013_max_runner_credentials.sql
```

These commands assume the operator has already selected the expected database using the deployment's normal secure connection setup. Runtime server access must use the existing server-only RLS-bypass pattern; do not add public policies for the challenge or Max tables. Validate the new Max primary key is `(user_id, id)` and that the challenge table exists before releasing the server. No project endpoint in the previous app writes on a slug-only upsert; any out-of-repo writer must use `(user_id, id)` before cutover. The 0011 DDL takes an exclusive table lock and preserves project rows. After duplicate slugs legitimately exist across tenants, putting back a global slug key is not a safe rollback; leave the compound key in place. Apple challenge DDL does not change account or device rows. Leave the new table in place on rollback; stop serving Apple sign-in rather than fall back to accepting an old challenge-less assertion. Do not remove or reapply the Max base migration on a populated database.

## Server before native clients

1. Deploy the challenged Apple server and private data gate after DDL. `POST /api/arca/auth/apple/challenge` verifies the device token and returns a challenge for that device only. The iOS app supplies it to Apple's sheet and submits the resulting identity token with the same challenge and device. The server compares the signed claim, atomically consumes the challenge, and writes the device claim in the same transaction. Each new challenge for a device replaces its previous challenge for Apple sign-in, and an expired challenge requires a fresh attempt. Existing sessions, linked devices, Google sign-in, and magic-link login are not invalidated by this schema update.
2. Release the matching native client after the server is ready. Apple sign-in is new relative to `origin/main`; intermediate `mac-sync` builds had a challenge-less flow. Those builds receive `426 client_upgrade_required` if they attempt Apple sign-in now. Their existing UI reports sign-in failure; tell affected users to update or choose Google. Never put the challenge-less route back online to help an older client.
3. For Composio, the new client attaches the already-stored device proof only to the app-owned HTTPS connector proxy; it does not mint a device on background connector refresh, attach account credentials to direct Composio endpoints, or follow redirects on connector requests. Users can sign in and complete device setup/re-pair, then reconnect the supported provider in ARCA. Direct locally configured Composio keys still go to the provider directly. User-selected cloud base overrides are not trusted destinations for connector credentials.

## Compatibility by credential

| Credential | Private Brain / ARCA Connect | Composio proxy | Stateless provider service |
| --- | --- | --- | --- |
| Legacy or new free install grant alone | Denied | Denied (`401 connector_sign_in_required`) | Handled by the metered provider routes; no private-data entitlement |
| Verified device, not linked | Brain only in the existing `device:` namespace; no ARCA Connect account proof | Denied unless a separate approved personal invite authorizes its own entity | Free policy unless another account credential authorizes paid access |
| Verified device with a real account claim | Account Brain and Connect proof remain available | Own real-account connector entity | Paid only from verified server-side account/plan; update the native clients to carry proof on metered routes |
| Explicit verified account session | Account Brain/Connect | Explicit account bearer only; ambient cookie is not forwarded for provider actions | Same verified plan rules |
| Approved signed personal invite | Only its existing invite-owned Brain namespace, not Connect proof | Existing invite connector entity if no verified account or linked device takes precedence | The invite's existing explicitly authorized scope |

Do not map an old install-derived email, historic Brain owner, or Composio entity to the user's real account. Existing approved real-email invites retain their own scope. If a linked account has a different identity from an approved invite, linked-account calls use the linked account, and previously saved IDs for the invite entity do not acquire access. Reconnect under the linked account to continue. Older clients that only send an install grant lose private proxy access and must update/re-pair; old clients with an approved personal invite retain invite-scoped proxy access.

## Max runner provisioning and cutover

Leave all old runner processes offline. Deploy the schema and server everywhere before provisioning or starting an updated runner. Any old server still accepting ordinary device-token writes for runner events is an unsafe fallback; do not run old and new writers in parallel. Existing `max_runners` rows acquire no privilege from the migration. Ordinary native reads and `user_msg` with actor `user` still work; legacy external writers must use this human message shape or stop. When retiring this boundary, take the runner offline and revoke the proof before considering rollback; don't expose earlier unscoped runner routes.

For each approved runner, separately verify its existing device ID and expected account. Use the designated trusted secret store to generate an independent 32-byte random value; store its unpadded base64url representation as the runner's Keychain item `arca-max` / `runner-proof`, separate from the paired device token. Store only the lowercase hexadecimal SHA-256 digest of the **decoded 32 bytes** in `max_runners.credential_hash` for that device. The server requires both proofs. Do not pass cleartext proof in argv, commit it, paste it into a report, or enable HTTP credential-header logging. A deployment operator can provision the hash with a parameterized transaction (the parameters below are verified values, not user-supplied input):

```sql
-- $1: runner credential hash; $2: approved device id; $3: expected account user id.
INSERT INTO max_runners (id, user_id, credential_hash, last_seen)
SELECT id, user_id, $1, to_timestamp(0) FROM devices
WHERE id = $2 AND user_id = $3 AND organization_id IS NOT NULL AND claimed_at IS NOT NULL
ON CONFLICT (id) DO UPDATE SET credential_hash = excluded.credential_hash,
  user_id = excluded.user_id, caps = '[]'::jsonb, last_seen = to_timestamp(0)
RETURNING id;
```

Expect exactly one returned row; otherwise stop and verify the pairing. Revoke with a parameterized `UPDATE max_runners SET credential_hash = NULL WHERE id = $1`, then remove the obsolete runner proof from the local secret store. Rotation uses a new random value and the same provision workflow. Hash updates rotate the credential generation, and account claim writes rotate the device's claim epoch independently. Do not migrate an old device token into the `runner-proof` slot.

Runner discovery uses `x-arca-max-runner: 1` and the independent `x-arca-max-runner-proof` header with no `x-arca-max-scope`. It returns no events, only an opaque versioned scope and a high-water cursor. Every subsequent runner page, heartbeat, and reply must carry the same scope; old scopes receive `412`, and absent/invalid/revoked independent proof is rejected. The client must discard stale pending work and skip historical commands on a claim change; the operator must not restart an old binary to work around rejection. The runner is still status-only. Provisioning is not approval for access to files, arbitrary commands, or outbound work.

## Operator action and release limits

Before promoting the server, complete [capped transcription acceptance](ARCA-CAPPED-TRANSCRIPTION.md) in the exact Linux function artifact. The code does not bundle the required decoder.

This patch is not credential revocation or an incident backfill. Do not copy historical installation identifiers into tickets or reports. Separately determine where older grants were issued/used, expire or revoke affected grants under the beta signing setup (a shared signing key rotation also invalidates unaffected invites), and reissue verified personal credentials as needed. If existing provider connections might have been exposed, revoke those connections with the provider and re-pair after the fix. Inspect previously created install-linked private state for authorized handling; do not migrate it automatically. Likewise, older Max relay event history may already contain invalid payloads or recognizable secret shapes; check existing data before reusing it and follow the appropriate retention/revocation procedure rather than deleting append-only records silently.

Synthetic checks cover server auth matrices, current device ownership, idempotency, migrations, client credential destinations, and redirect refusal. They do not confirm deployed Apple/Composio behavior, an installed client, operator migration execution, or incident closure. The provider allowlist was mapped to the native connector call sites; production provider compatibility still requires release validation with an approved sandbox/test account outside this change session.
