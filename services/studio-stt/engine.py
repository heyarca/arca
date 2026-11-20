"""ARCA Studio STT engine: Silero VAD + mlx-whisper.

VAD runs first. Whisper only decodes the speech regions (`clip_timestamps`),
so long silences never reach the decoder, which is where whisper invents
"시청해 주셔서 감사합니다" and repetition loops. Timestamps stay on the original
timeline, so the app gets the same segment shape whisper-1 verbose_json gives.
"""
from __future__ import annotations

import os
import re
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

import numpy as np

SR = 16_000
HERE = os.path.dirname(os.path.abspath(__file__))
VAD_PATH = os.environ.get("ARCA_STT_VAD", os.path.join(HERE, "models", "silero_vad.onnx"))

MODELS = {
    "turbo": "whisper-large-v3-turbo",
    "large-v3": "whisper-large-v3-mlx",
}
MAX_DECODE_SECONDS = 10 * 60
MAX_PCM_BYTES = MAX_DECODE_SECONDS * SR * 2  # signed 16-bit mono
FFMPEG_TIMEOUT_SECONDS = 30


def model_path(model: str) -> str:
    directory = Path(HERE, "models", MODELS[model]) if model in MODELS else Path(model).expanduser()
    if not (directory / "config.json").is_file() or not any(
        (directory / name).is_file() for name in ("weights.safetensors", "weights.npz")
    ):
        raise ValueError(f"Whisper model is not provisioned in {directory}")
    return str(directory.resolve())

# Phrases whisper produces from silence/noise on Korean and English audio
# (YouTube-outro training data). Dropped only when the segment is also short
# or low-confidence, so a person really saying them is kept.
HALLUCINATIONS = [
    "시청해 주셔서 감사합니다", "시청해주셔서 감사합니다", "구독과 좋아요", "구독 좋아요",
    "MBC 뉴스", "KBS 뉴스", "SBS 뉴스", "이덕영입니다", "다음 영상에서 만나요",
    "자막 제공", "자막by", "한글자막", "thank you for watching", "thanks for watching",
    "please subscribe", "amara.org",
]


def load_audio(path: str) -> np.ndarray:
    # fd: preserves seeking for M4A without granting the demuxer file/URL access.
    with open(path, "rb") as audio:
        out = subprocess.run(
            ["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "1",
             "-protocol_whitelist", "fd,pipe", "-format_whitelist", "mov,wav,mp3,ogg,matroska,flac",
             "-i", "fd:", "-map", "0:a:0", "-f", "s16le", "-ac", "1", "-ar", str(SR),
             "-fs", str(MAX_PCM_BYTES + 1), "pipe:1"],
            stdin=audio, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            check=True, timeout=FFMPEG_TIMEOUT_SECONDS,
        ).stdout
    if not out or len(out) > MAX_PCM_BYTES or len(out) % 2:
        raise ValueError("audio is empty, incomplete, or exceeds the decoded duration limit")
    return np.frombuffer(out, "<i2").astype(np.float32) / 32768.0


class SileroVAD:
    """Silero VAD v5 ONNX, 512-sample frames at 16 kHz with 64-sample context."""

    def __init__(self, path: str = VAD_PATH):
        import onnxruntime as ort

        opts = ort.SessionOptions()
        opts.intra_op_num_threads = 1
        opts.inter_op_num_threads = 1
        self.sess = ort.InferenceSession(path, sess_options=opts, providers=["CPUExecutionProvider"])

    def probs(self, audio: np.ndarray) -> np.ndarray:
        frame, ctx_n = 512, 64
        state = np.zeros((2, 1, 128), np.float32)
        context = np.zeros((1, ctx_n), np.float32)
        sr = np.array(SR, np.int64)
        n = int(np.ceil(len(audio) / frame))
        padded = np.zeros(n * frame, np.float32)
        padded[: len(audio)] = audio
        out = np.empty(n, np.float32)
        for i in range(n):
            x = padded[i * frame:(i + 1) * frame][None, :]
            x = np.concatenate([context, x], axis=1)
            p, state = self.sess.run(None, {"input": x, "state": state, "sr": sr})
            context = x[:, -ctx_n:]
            out[i] = float(p.reshape(-1)[0])
        return out

    def regions(self, audio: np.ndarray, threshold=0.35, min_speech=0.25, merge_gap=1.0, pad=0.3):
        p = self.probs(audio)
        hop = 512 / SR
        neg = max(threshold - 0.15, 0.01)
        regs, start, on = [], 0.0, False
        for i, v in enumerate(p):
            t = i * hop
            if not on and v >= threshold:
                on, start = True, t
            elif on and v < neg:
                on = False
                regs.append([start, t])
        if on:
            regs.append([start, len(p) * hop])
        regs = [r for r in regs if r[1] - r[0] >= min_speech]
        dur = len(audio) / SR
        merged: list[list[float]] = []
        for s, e in regs:
            s, e = max(0.0, s - pad), min(dur, e + pad)
            if merged and s - merged[-1][1] <= merge_gap:
                merged[-1][1] = max(merged[-1][1], e)
            else:
                merged.append([s, e])
        return merged


@dataclass
class Result:
    text: str
    duration: float
    segments: list
    language: str | None
    speech_seconds: float
    elapsed: float


_vad: SileroVAD | None = None


def _get_vad() -> SileroVAD:
    global _vad
    if _vad is None:
        _vad = SileroVAD()
    return _vad


def _is_hallucination(seg: dict) -> bool:
    t = re.sub(r"\s+", " ", seg.get("text", "")).strip().lower()
    if not t:
        return True
    hit = any(h.lower() in t for h in HALLUCINATIONS)
    if hit and (len(t) < 40 or seg.get("no_speech_prob", 0) > 0.3 or seg.get("avg_logprob", 0) < -0.8):
        return True
    # A segment that is one token repeated (loop) is dropped.
    words = t.split()
    if len(words) >= 8 and len(set(words)) / len(words) < 0.2:
        return True
    return False


def norm_key(s: str) -> str:
    return re.sub(r"[\s\.,!?…~]", "", s.lower())


_LOOP = re.compile(r"((?:\S+\s+){1,8}?\S+?)(?:[\s,\.]+\1){3,}")


def collapse_loops(text: str) -> str:
    """A phrase of 1-9 words repeated 4+ times back to back keeps one copy."""
    prev = None
    while prev != text:
        prev = text
        text = _LOOP.sub(r"\1", text)
    return text


def _overlap(s: float, e: float, regs) -> float:
    tot = 0.0
    for a, b in regs:
        if b <= s:
            continue
        if a >= e:
            break
        tot += min(b, e) - max(a, s)
    return tot


def transcribe(path: str, model: str = "turbo", language: str | None = "ko", prompt: str | None = None,
               use_vad: bool = True, vad_mode: str = "filter") -> Result:
    """vad_mode: "filter" decodes the whole clip (whisper keeps its context) and then drops
    segments that sit in VAD silence; "clip" decodes only the VAD regions. "filter" scored
    higher on real recordings; both stop the silence hallucinations."""
    import mlx_whisper

    t0 = time.time()
    audio = load_audio(path)
    dur = len(audio) / SR
    kwargs = dict(
        path_or_hf_repo=model_path(model),
        temperature=(0.0, 0.2, 0.4, 0.6, 0.8),
        condition_on_previous_text=False,
        compression_ratio_threshold=2.4,
        logprob_threshold=-1.0,
        no_speech_threshold=0.6,
        initial_prompt=prompt,
        verbose=None,
    )
    if language and language != "auto":
        kwargs["language"] = language
    speech = dur
    if use_vad:
        regs = _get_vad().regions(audio)
        speech = sum(e - s for s, e in regs)
        if not regs:
            return Result("", dur, [], language, 0.0, time.time() - t0)
        if vad_mode == "clip":
            kwargs["clip_timestamps"] = [x for r in regs for x in r]
    else:
        regs = None
    out = mlx_whisper.transcribe(audio, **kwargs)
    segs = []
    for s in out.get("segments", []):
        if _is_hallucination(s):
            continue
        if regs is not None and vad_mode == "filter":
            s0, s1 = float(s["start"]), float(s["end"])
            if s1 - s0 > 0 and _overlap(s0, s1, regs) / (s1 - s0) < 0.1:
                continue
        txt = collapse_loops(s.get("text", "").strip())
        if not txt:
            continue
        # Same text three times in a row is a decoder loop, not speech.
        if len(segs) >= 2 and norm_key(txt) == norm_key(segs[-1]["text"]) == norm_key(segs[-2]["text"]):
            continue
        segs.append({"text": txt, "start": round(float(s["start"]), 2), "end": round(float(s["end"]), 2)})
    text = " ".join(s["text"] for s in segs)
    return Result(text, dur, segs, out.get("language"), speech, time.time() - t0)
