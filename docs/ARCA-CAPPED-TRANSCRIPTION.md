# Deploying the capped transcription route

A capped request must reserve the duration of the audio **the provider will receive**. The route decodes the first audio stream to mono 16 kHz signed 16-bit PCM, wraps those samples in a WAV, and reserves their measured duration before calling the selected provider. Quiet samples at the end still count. Scribe’s last word timestamp and the duration claimed by a client are not duration measurements. This change does not select a new transcription provider.

## Requirements for the function artifact

- Provision a pinned, reviewed FFmpeg binary **in the Linux function that handles `/api/arca/transcribe`**. Set `ARCA_FFMPEG_PATH` to its absolute path. This is an executable location, not a switch for enforcing the cap. No binary is supplied by this repository. Verify provenance, checksum, redistribution terms, target architecture, shared libraries and platform packaging limits. The build machine having FFmpeg on `PATH` proves none of those things.
- The runtime must provide `/usr/bin/prlimit`, permit spawning a bounded subprocess, and allow a private, temporary, seekable and unlinkable input file. See `lib/arca/canonical-audio.ts` for the resource limits and allowed inputs. A missing decoder, denied invocation or busy decoder returns a retryable error without dispatching capped work; it does not grant unmetered access. Unsupported or overlong input is not silently truncated.
- Apply the account/ledger prerequisites in [the account rollout guide](ARCA-DEVICE-ACCOUNT-ROLLOUT.md) first. The operator must verify that the application role can atomically reserve and finish usage. Outstanding reservations with unknown provider outcomes are kept conservatively until the accounting month closes.

## Pre-cutover acceptance

Use a private preview with the **exact candidate artifact**, synthetic audio and a stub in place of each external provider. No real user audio or spending is necessary. Retain the artifact digest, FFmpeg version/configuration and test results for the release operator.

1. Send a generated mono AAC-LC M4A using the same AVFoundation settings as the app. Include a known tone followed by silence, and a normal multi-minute recording chunk. Run the deployed handler, not just a standalone command. At the stub, check that the payload is a WAV and that `(dataChunkBytes / 2) / 16000` agrees with the seconds reserved. Confirm the quiet tail is present. The billed unit is decoded audio duration, not container metadata or provider invoice reconciliation.
2. With the remaining allowance set below the measured duration, confirm denial **before** the stub receives anything. Two requests contending for one remaining allowance cannot both dispatch. Confirm that an acknowledged failure frees its seconds without erasing the attempt and that an unknown provider outcome does not free bytes that may already have been billed.
3. Exercise missing/unrunnable decoder, unsupported and overlong inputs, deadline, and temporary-store failures. No capped request in these cases may reach a provider. Verify a separate legitimately uncapped case retains its supported behavior. Verify new and existing client UX (including local fallback) before enabling the server release.

## Local regression, not hosted acceptance

With Node and PostgreSQL test binaries available, the following runs synthetic tests only. Set the two fixture variables for the native decoder test: without them the decoder test skips. Use an absolute path to a **synthetic AVFoundation M4A**, mono AAC-LC at 16 kHz / 32 kbps, encoded from a 2.048 s WAV with the first 1.25 s tone and the rest silence. Do not point it at a meeting recording. The database test creates a disposable local cluster; do not supply an existing database URL.

```sh
ARCA_AUDIO_TEST_FFMPEG=/absolute/path/to/ffmpeg \
ARCA_AUDIO_TEST_APPLE_FIXTURE=/absolute/path/to/synthetic-tone-and-silence.m4a \
node --experimental-strip-types --import ./scripts/test-alias.mjs --test --test-force-exit \
  lib/arca/canonical-audio.test.ts lib/arca/cloud-meter.test.ts
```

This validates the decoder and reservation behavior with local fixtures. It does not certify the production runtime or authorize a deployment. If the exact hosted artifact has not passed acceptance, do not promote it. Do not bypass reservations or switch to a different processor to make the check pass.
