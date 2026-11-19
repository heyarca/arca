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
import shutil
import tempfile
import time
from contextlib import asynccontextmanager

from fastapi import FastAPI, Header, HTTPException, Request
from fastapi.responses import JSONResponse
from starlette.datastructures import UploadFile
from starlette.formparsers import MultiPartException, MultiPartParser
from starlette.requests import ClientDisconnect

import engine

TOKEN = os.environ.get("ARCA_STT_TOKEN", "")
MODEL = os.environ.get("ARCA_STT_MODEL", "turbo")
CONCURRENCY = int(os.environ.get("ARCA_STT_CONCURRENCY", "1"))
MAX_QUEUE = int(os.environ.get("ARCA_STT_MAX_QUEUE", "12"))
MAX_WAIT = float(os.environ.get("ARCA_STT_MAX_WAIT", "80"))
HARD_FILE_LIMIT = 25 * 1024 * 1024
MAX_BYTES = int(os.environ.get("ARCA_STT_MAX_BYTES", str(HARD_FILE_LIMIT)))
MULTIPART_OVERHEAD_BYTES = 64 * 1024
MAX_FIELD_BYTES = 16 * 1024

sem = asyncio.Semaphore(CONCURRENCY)
state = {"busy": 0, "queued": 0, "done": 0, "failed": 0, "rejected": 0, "audio_seconds": 0.0, "started": time.time()}


def log(event: str, **kw):
    print(event, " ".join(f"{k}={v}" for k, v in kw.items()), flush=True)


@asynccontextmanager
async def lifespan(_app: FastAPI):
    if not TOKEN:
        raise RuntimeError("Studio STT token is missing")
    if not 0 < MAX_BYTES <= HARD_FILE_LIMIT:
        raise RuntimeError("Studio STT file limit must be between 1 byte and 25 MiB")

    # Load local model weights and VAD so the first request isn't slow.
    def warm():
        import numpy as np
        import mlx_whisper

        mlx_whisper.transcribe(np.zeros(engine.SR, np.float32), path_or_hf_repo=engine.model_path(MODEL),
                               language="ko", verbose=None)
        engine._get_vad()

    if not shutil.which("ffmpeg"):
        raise RuntimeError("Studio STT needs ffmpeg on PATH")
    await asyncio.to_thread(warm)
    log("stt.ready", model=MODEL, concurrency=CONCURRENCY)
    yield


app = FastAPI(docs_url=None, redoc_url=None, openapi_url=None, lifespan=lifespan)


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


class BodyTooLarge(MultiPartException):
    pass


async def bounded_body(request: Request, limit: int):
    received = 0
    async for chunk in request.stream():
        received += len(chunk)
        if received > limit:
            raise BodyTooLarge("request too large")
        yield chunk


def decode(file: UploadFile, language: str | None, prompt: str | None):
    with tempfile.TemporaryDirectory(prefix="arca-stt-") as directory:
        path = os.path.join(directory, "audio")
        with open(path, "wb") as handle:
            shutil.copyfileobj(file.file, handle, length=64 * 1024)
        lang = None if language == "auto" else (language or "ko")
        return engine.transcribe(path, MODEL, lang, prompt or None, True)


@app.post("/v1/transcribe")
async def transcribe(request: Request):
    _auth(request.headers.get("authorization", ""))
    if request.headers.get("content-type", "").split(";", 1)[0].lower().strip() != "multipart/form-data":
        raise HTTPException(400, "multipart audio required")
    limit = MAX_BYTES + MULTIPART_OVERHEAD_BYTES
    length = request.headers.get("content-length")
    if length is not None:
        if not length.isascii() or not length.isdecimal():
            raise HTTPException(400, "invalid content-length")
        if len(length.lstrip("0")) > len(str(limit)) or int(length.lstrip("0") or "0") > limit:
            raise HTTPException(413, "request too large")
    if state["queued"] >= MAX_QUEUE:
        state["rejected"] += 1
        return JSONResponse({"error": "busy", "queued": state["queued"]}, status_code=503)

    t_in = time.monotonic()
    state["queued"] += 1
    form = None
    try:
        try:
            # The queue reservation covers the upload, parser, and wait for MLX.
            async with asyncio.timeout(MAX_WAIT):
                form = await MultiPartParser(
                    request.headers, bounded_body(request, limit),
                    max_files=1, max_fields=2, max_part_size=MAX_FIELD_BYTES,
                ).parse()
                file = form.get("file")
                if not isinstance(file, UploadFile) or not file.size:
                    raise HTTPException(400, "non-empty file required")
                if file.size > MAX_BYTES:
                    raise HTTPException(413, "file too large")
                language = form.get("language")
                prompt = form.get("prompt")
                await sem.acquire()
        except BodyTooLarge:
            raise HTTPException(413, "request too large") from None
        except (MultiPartException, ClientDisconnect):
            raise HTTPException(400, "invalid multipart audio") from None
        except TimeoutError:
            state["rejected"] += 1
            return JSONResponse({"error": "busy", "waited": round(time.monotonic() - t_in, 1)}, status_code=503)
        finally:
            state["queued"] -= 1

        wait = time.monotonic() - t_in
        state["busy"] += 1
        try:
            job = asyncio.create_task(asyncio.to_thread(
                decode, file, language if isinstance(language, str) else None, prompt if isinstance(prompt, str) else None,
            ))
            try:
                r = await asyncio.shield(job)
            except asyncio.CancelledError:
                # The native decoder cannot be interrupted by cancelling its await.
                # Keep the source file and worker slot until it actually returns.
                await asyncio.gather(job, return_exceptions=True)
                raise
            state["done"] += 1
            state["audio_seconds"] += r.duration
            log("stt.done", bytes=file.size, dur=round(r.duration, 1), elapsed=round(r.elapsed, 2),
                wait=round(wait, 2), segs=len(r.segments))
            return {"text": r.text, "duration": r.duration, "segments": r.segments, "language": r.language,
                    "model": f"studio-{MODEL}", "elapsed": round(r.elapsed, 2), "queue_wait": round(wait, 2)}
        except Exception as exc:  # decode failure, bad audio
            state["failed"] += 1
            log("stt.failed", bytes=file.size, err=type(exc).__name__)
            return JSONResponse({"error": "transcription failed"}, status_code=400)
        finally:
            state["busy"] -= 1
            sem.release()
    finally:
        if form is not None:
            await form.close()
