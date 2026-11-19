# ARCA device account and Max rollout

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

## Operator action and release limits

This patch is not credential revocation or an incident backfill. Do not copy historical installation identifiers into tickets or reports. Separately determine where older grants were issued/used, expire or revoke affected grants under the beta signing setup (a shared signing key rotation also invalidates unaffected invites), and reissue verified personal credentials as needed. If existing provider connections might have been exposed, revoke those connections with the provider and re-pair after the fix. Inspect previously created install-linked private state for authorized handling; do not migrate it automatically. Likewise, older Max relay event history may already contain invalid payloads or recognizable secret shapes; check existing data before reusing it and follow the appropriate retention/revocation procedure rather than deleting append-only records silently.

Synthetic checks cover server auth matrices, current device ownership, idempotency, migrations, client credential destinations, and redirect refusal. They do not confirm deployed Apple/Composio behavior, an installed client, operator migration execution, or incident closure. The provider allowlist was mapped to the native connector call sites; production provider compatibility still requires release validation with an approved sandbox/test account outside this change session.
