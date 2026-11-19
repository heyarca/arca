# ARCA Core push-to-talk endpoint

`POST /api/device/talk` is an explicitly provisioned, single-device integration.
It sends the turn to the configured OpenAI STT and chat models, then streams
ElevenLabs speech. It does not read Brain memory, use `ARCA_HARDWARE_MAIL_TO` or
write transcripts. Do not use a recorder token, reuse the credential across a
fleet, or distribute it in firmware images.

Provision a fresh random `ARCA_DEVICE_TALK_TOKEN` as a server secret and place
the same value in the approved talk client's private configuration. Send it in
`x-arca-device-token` or `Authorization: Bearer …`. If a previous client used
`ARCA_INGEST_TOKEN` for both routes, change only the talk credential; the upload
route retains its own token. To revoke access, remove the talk secret from the
serving deployment; to rotate it, replace it on the server and the talk client.
Old credentials are not accepted. Review consent and provider routing before a
live deployment. A multi-device rollout needs user/device pairing and quotas.

Send a mono, 16 kHz, 16-bit PCM WAV as the raw body or as the `audio` field in
multipart. A successful request returns `application/octet-stream` containing
raw signed little-endian PCM, 16 kHz mono, without a WAV header. The byte layout
has not changed; old clients that match `audio/L16` literally must accept the
corrected type. `audio/L16` would mean big-endian samples. `x-arca-transcript`
and `x-arca-reply` carry percent-encoded UTF-8; truncated headers always end on
a complete character. Empty/no-speech turns return 204.

Run the mocked route tests from the repo root (Node 22.15 or newer):

```sh
env -i PATH="$PATH" node --experimental-strip-types --import ./scripts/test-alias.mjs --test app/api/device/talk/route.test.ts
```
