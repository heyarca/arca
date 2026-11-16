# studio-stt — ARCA transcription on Arca Labs' Mac Studio

Replaces OpenAI `whisper-1` for `/api/arca/transcribe` when the Vercel env has
`ARCA_TRANSCRIBE_BACKEND=studio`. No OpenAI fallback: if the Studio can't
answer, the API returns 503 and the app transcribes on the device.

```
iPhone/Mac app ──► Vercel /api/arca/transcribe (caps, auth, usage row)
                     │  Bearer ARCA_STUDIO_STT_TOKEN
                     ▼
   https://arca-studio-stt.arca-labs.workers.dev   (Cloudflare Worker, 2 paths only)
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

- One decode at a time (`ARCA_STT_CONCURRENCY=1`), queue of 12, a job that would
  wait over 80 s gets 503 `busy` (the app retries, then goes on-device).
- launchd: `Nice 10`, `ProcessType Background`, `LowPriorityIO` — renders and the
  local LLM keep priority.
- Throughput measured on the Studio (M4 Max): 5-min clip in 4–14 s, ~42× realtime
  on average with VAD.

## Install (on the Studio, user `arca`)

```
~/work/arca-stt/              engine.py server.py run.sh .venv/ models/silero_vad.onnx
~/work/arca-stt/.token        bearer token, mode 600 (same value as Vercel ARCA_STUDIO_STT_TOKEN)
~/work/arca-stt/.cf_tunnel_token  tunnel connector token, mode 600
~/Library/LaunchAgents/com.arca.stt.plist, com.arca.stt-tunnel.plist
launchctl bootstrap user/$(id -u) ~/Library/LaunchAgents/com.arca.stt.plist
```

`uv venv -p 3.12 .venv && uv pip install mlx-whisper onnxruntime numpy fastapi uvicorn python-multipart`.
Worker: `cd worker && npx wrangler deploy` (account Minsungp@icloud.com, VPC service
`arca-studio-stt` → tunnel `arca-studio-stt`, 127.0.0.1:18090).

## Benchmark

`bench.py <model> filter clips/*.m4a` then `bench_compare.py` (character agreement
vs OpenAI and vs ElevenLabs Scribe v2). Results are in the PR description.
