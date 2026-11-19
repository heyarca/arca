# studio-stt — ARCA transcription on Arca Labs' Mac Studio

This service can be deployed and validated independently. PR #49 does not
route app recordings to the Studio or change the app's existing Whisper/Scribe
selection. A future cutover needs approved privacy disclosures, an explicit
product decision, and successful staged validation. Setting environment values
alone does not change where the app sends recordings.

```
Approved staging operator (synthetic audio only)
                     │  Bearer ARCA_STT_TOKEN
                     ▼
   https://arca-studio-stt.arca-labs.workers.dev   (Cloudflare Worker)
                     │  Workers VPC binding → Cloudflare Tunnel "arca-studio-stt"
                     ▼
   Mac Studio 127.0.0.1:18090  (launchd com.arca.stt, user `arca`)
     uvicorn server.py → engine.py: Silero VAD + mlx-whisper large-v3-turbo
```

The Studio has no open inbound port. Only `GET /healthz` and `POST /v1/transcribe`
(`GET /v1/stats` with auth) get through the Worker.

## Engine

- `mlx-community/whisper-large-v3-turbo`, `language=ko` unless the app sends
  `auto`, `condition_on_previous_text=False`, temperature fallback 0→0.8.
- Silero VAD v5 (ONNX, CPU) marks speech. The whole clip is decoded (whisper keeps
  its context; decoding only VAD islands scored worse on real recordings), then any
  segment with <10% overlap with speech is dropped. Known silence phrases
  ("시청해 주셔서 감사합니다", "thanks for watching", …) are dropped when short or
  low-confidence, a phrase repeated 4+ times in a row is collapsed, and a segment
  repeated 3× in a row is dropped.
- Same response shape as whisper-1 `verbose_json` (`text`, `duration`,
  `segments[{text,start,end}]`), so the app needs no change.

## Load

- One decode at a time (`ARCA_STT_CONCURRENCY=1`) and up to 12 requests uploading,
  parsing, or waiting for the decoder. An upload and queue wait share an 80 s
  deadline. Over capacity or deadline, return 503 `busy` for on-device fallback.
- The Worker and Studio both authenticate before accepting multipart data. The
  Worker admits up to 25 MiB plus 64 KiB of form overhead. The Studio caps each
  file at 25 MiB by default (`ARCA_STT_MAX_BYTES` may lower this) and each text
  field at 16 KiB. Decoded audio is limited to 10 minutes; FFmpeg is timed out
  after 30 s. These limits bound work even for compressed recordings.
- launchd: `Nice 10`, `ProcessType Background`, `LowPriorityIO` — renders and the
  local LLM keep priority.
- Throughput measured on the Studio (M4 Max): 5-min clip in 4–14 s, ~42× realtime
  on average with VAD.

## Provision an offline Studio (operator runbook)

Use a dedicated, non-admin `arca` macOS account on Apple Silicon. The supplied
launch agents assume `/Users/arca/work/arca-stt`; adapt all service and log
paths together for another account. Keep the service bound to loopback.

1. In a controlled, connected staging environment, prepare Python 3.12, `uv`,
   Homebrew FFmpeg and `cloudflared`, plus a wheelhouse for `requirements.txt` and
   the ASGI dependencies in `requirements-http.txt`. Use reviewed versions and
   verify checksums. Install FFmpeg and `cloudflared` through your approved
   package source (for a connected staging machine: `brew install ffmpeg
   cloudflared`). The supplied launcher expects `ffmpeg` on
   `/opt/homebrew/bin:/usr/bin:/bin`; verify `ffmpeg -version` and that
   `ffmpeg -protocols` lists `fd` (needed to seek on local input without enabling
   filename or network protocols for uploaded media).
2. From approved upstream revisions pinned by commit, obtain `config.json` and
   `weights.safetensors` (or `weights.npz`) from
   `mlx-community/whisper-large-v3-turbo`, plus the Silero v5 `silero_vad.onnx`
   compatible with this engine. Record file hashes and transfer regular files,
   not symlinks into another account's Hugging Face cache. On the Studio, verify
   the hashes and place the files at
   `~/work/arca-stt/models/whisper-large-v3-turbo/` and
   `~/work/arca-stt/models/silero_vad.onnx`. If you use `large-v3`, instead
   provision the corresponding MLX files in `models/whisper-large-v3-mlx/`.
   The service resolves local files directly, forces offline Hub mode, and
   fails startup if the model or VAD cannot be loaded; it never fetches models.
3. Copy `engine.py`, `server.py`, `run.sh`, and the two requirements files to
   `~/work/arca-stt/`. As `arca`, create the venv and install wheels from the
   approved local wheelhouse, with network resolution disabled:

   ```sh
   cd ~/work/arca-stt
   uv venv --offline --no-python-downloads -p /path/to/approved/python3.12 .venv
   uv pip install --offline --no-index --find-links /path/to/verified/wheelhouse -r requirements.txt
   mkdir -p -m 700 logs
   ```

4. Via the deployment secret manager, provision one random base64url or hex
   bearer credential. Put it in `.token` in the service directory, set mode
   `600`, and configure the **same** value as the Worker's `ARCA_STT_TOKEN`
   secret. `run.sh` fails if the file is unreadable or empty. Use a separate
   mode-`600` `.cf_tunnel_token` for the tunnel connector. Do not check in
   either file, use plaintext Worker vars, or pass credentials on the command
   line. Rotate the Studio and Worker credentials together in a maintenance
   window; mismatches fail closed. Do not configure this credential in the app
   deployment: its transcription route does not call Studio.
5. With the log directory already present, validate the plists with `plutil -lint`,
   copy them to `~/Library/LaunchAgents/`, and bootstrap both in the `arca`
   user domain only after deployment approval. The Worker needs a Workers VPC
   binding named `STUDIO` pointing to the tunnel's loopback service on port 18090.
   Verify the binding ID belongs to the intended account before deployment.
   A Worker's bare health route is public; stats and transcription need the
   credential. If upgrading an existing service, provision the Worker secret
   **before** deploying the updated Worker. The old Worker may forward without
   an edge check, so do not leave it live as a rollback path after migration.

For staged acceptance only, confirm the exact Worker origin below belongs to the
reviewed Cloudflare deployment. Use an operator-created synthetic WAV fixture
(silence or a generated tone, never a person's recording) and a private mode-600
header file containing `Authorization: Bearer …`, obtained through the secret
manager. Require HTTP 200 and the documented JSON response shape. Do not follow
redirects or replace the fixed origin with a URL from the environment:

```sh
status=$(curl -q --silent --show-error --proto '=https' --max-redirs 0 \
  --header @/path/to/private-test-header \
  --form 'file=@/path/to/synthetic.wav;type=audio/wav' \
  --output /path/to/private-synthetic-result.json --write-out '%{http_code}' \
  'https://arca-studio-stt.arca-labs.workers.dev/v1/transcribe') && test "$status" = 200
```

`-q` disables curl config; the command does not request redirect following. If
any request is redirected, reject the result instead of reposting it. This
runbook does not authorize a live cutover. Verify the local-only service
binding, offline readiness, and edge/origin limits and get approval for the
actual provider routing and updated privacy notice before any future app
integration.

## Synthetic tests (no models, tunnel, or service)

Install `requirements-http.txt`, `numpy`, and `httpx` in a local test venv from
approved packages. From this directory:

```sh
env -i PATH="$PATH" PYTHONDONTWRITEBYTECODE=1 .venv/bin/python -m unittest discover -s tests -v
env -i PATH="$PATH" node --test worker/index.test.mjs
```

The Python tests use an in-process ASGI transport and stub the model/decoder;
the Worker test uses an in-process VPC binding. They never call live providers.

## Benchmark (opt-in, approved inputs only)

After provisioning local models, `bench.py <model> filter clips/*.m4a` generates
local files in `out/`. Pass the directory with these outputs and your approved
reference files explicitly:

```sh
.venv/bin/python bench_compare.py --data-dir /path/to/approved/fixtures turbo-filter
```

The fixture directory contains `openai/<clip>.json`, optionally
`scribe/<clip>.json`, and `out/<model>/<clip>.json`. For the legacy benchmark's
combined Scribe transcript only, supply `--scribe-source /path/to/transcript.json`.
If omitted, comparisons use per-clip Scribe files where present and otherwise
report OpenAI agreement only. Never add recordings, transcripts, or derived
benchmark artifacts to Git.
