"""ARCA Studio transcription service.

POST /v1/transcribe  (multipart: file, language?, prompt?)  Authorization: ***
  -> {text, duration, segments[{text,start,end}], language, model, elapsed, queue_wait}
GET  /healthz        -> {ok, model, busy, queued}   (no auth, no content)

One decode at a time (MLX shares the GPU with renders and the local LLM), a short
bounded queue, and a max queue wait: a job that would wait too long gets 503
`busy` at once so the caller can fall back to on-device transcription instead of
holding the request open. Audio is written to a private temp file, decoded, and
deleted in the same request; nothing is logged except sizes and timings.
"""
from __future__ import annotations

import asyncio
import hmac
import os
import sys
import tempfile
import time

from fastapi import FastAPI, File, Form, Header, HTTPException, UploadFile
from fastapi.responses import JSONResponse

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import engine  # noqa: E402

TOKEN = os.environ.get("ARCA_STT_TOKEN", "")
MODEL = os.environ.get("ARCA_STT_MODEL", "turbo")
CONCURRENCY = int(os.environ.get("ARCA_STT_CONCURRENCY", "1"))
MAX_QUEUE = int(os.environ.get("ARCA_STT_MAX_QUEUE", "12"))
MAX_WAIT = float(os.environ.get("ARCA_STT_MAX_WAIT", "80"))
MAX_BYTES = int(os.environ.get("ARCA_STT_MAX_BYTES", str(25 * 1024 * 1024)))

app = FastAPI(docs_url=None, redoc_url=None, openapi_url=None)
sem = asyncio.Semaphore(CONCURRENCY)
state = {"busy": 0, "queued": 0, "done": 0, "failed": 0, "rejected": 0, "audio_seconds": 0.0, "started": time.time()}


def log(event: str, **kw):
    print(event, " ".join(f"{k}={v}" for k, v in kw.items()), flush=True)


@app.on_event("startup")
async def warm():
    # Load model weights + VAD once so the first real request isn't slow.
    def _warm():
        import numpy as np
        import mlx_whisper

        mlx_whisper.transcribe(np.zeros(engine.SR, np.float32), path_or_hf_repo=engine.MODELS.get(MODEL, MODEL),
                               language="ko", verbose=None)
        engine._get_vad()

    await asyncio.to_thread(_warm)
    log("stt.ready", model=MODEL, concurrency=CONCURRENCY)


@app.get("/healthz")
async def healthz():
    return {"ok": True, "model": MODEL, "busy": state["busy"], "queued": state["queued"]}


@app.get("/v1/stats")
async def stats(authorization: str = Header(default="")):
    _auth(authorization)
    return state


def _auth(header: str):
    if not TOKEN:
        raise HTTPException(503, "service has no token configured")
    given = header[7:] if header.lower().startswith("bearer ") else ""
    if not hmac.compare_digest(given.encode(), TOKEN.encode()):
        raise HTTPException(401, "unauthorized")


@app.post("/v1/transcribe")
async def transcribe(
    file: UploadFile = File(...),
    language: str | None = Form(default=None),
    prompt: str | None = Form(default=None),
    authorization: str = Header(default=""),
):
    _auth(authorization)
    if state["queued"] >= MAX_QUEUE:
        state["rejected"] += 1
        return JSONResponse({"error": "busy", "queued": state["queued"]}, status_code=503)
    data = await file.read()
    if not data:
        raise HTTPException(400, "empty file")
    if len(data) > MAX_BYTES:
        raise HTTPException(413, "file too large")
    suffix = os.path.splitext(file.filename or "clip.m4a")[1] or ".m4a"
    t_in = time.time()
    state["queued"] += 1
    try:
        await asyncio.wait_for(sem.acquire(), timeout=MAX_WAIT)
    except asyncio.TimeoutError:
        state["rejected"] += 1
        return JSONResponse({"error": "busy", "waited": round(time.time() - t_in, 1)}, status_code=503)
    finally:
        state["queued"] -= 1
    wait = time.time() - t_in
    state["busy"] += 1
    fd, path = tempfile.mkstemp(suffix=suffix, prefix="arca-stt-")
    try:
        with os.fdopen(fd, "wb") as fh:
            fh.write(data)
        lang = None if (language or "ko") == "auto" else (language or "ko")
        r = await asyncio.to_thread(engine.transcribe, path, MODEL, lang, prompt or None, True)
        state["done"] += 1
        state["audio_seconds"] += r.duration
        log("stt.done", bytes=len(data), dur=round(r.duration, 1), elapsed=round(r.elapsed, 2),
            wait=round(wait, 2), segs=len(r.segments))
        return {"text": r.text, "duration": r.duration, "segments": r.segments, "language": r.language,
                "model": f"studio-{MODEL}", "elapsed": round(r.elapsed, 2), "queue_wait": round(wait, 2)}
    except Exception as exc:  # decode failure, bad audio
        state["failed"] += 1
        log("stt.failed", bytes=len(data), err=type(exc).__name__)
        return JSONResponse({"error": f"transcription failed: {type(exc).__name__}"}, status_code=400)
    finally:
        state["busy"] -= 1
        sem.release()
        try:
            os.unlink(path)
        except OSError:
            pass
