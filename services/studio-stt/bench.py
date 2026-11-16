"""Benchmark runner: python bench.py <model> <use_vad 0|1> clips/*.m4a -> out/<model>[-novad]/<name>.json"""
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import engine  # noqa: E402

model, vad, files = sys.argv[1], sys.argv[2], sys.argv[3:]
use_vad = vad != "0"
vad_mode = vad if vad in ("filter", "clip") else "filter"
tag = model + ("-" + vad_mode if use_vad else "-novad")
os.makedirs(f"out/{tag}", exist_ok=True)
# warm-up so model load is not counted in xRT
engine.transcribe(files[0], model=model, use_vad=use_vad, vad_mode=vad_mode)
for f in files:
    name = os.path.splitext(os.path.basename(f))[0]
    r = engine.transcribe(f, model=model, use_vad=use_vad, vad_mode=vad_mode)
    json.dump({"text": r.text, "duration": r.duration, "segments": r.segments, "elapsed": r.elapsed,
               "speech_seconds": r.speech_seconds}, open(f"out/{tag}/{name}.json", "w"), ensure_ascii=False)
    print(f"{tag} {name} dur={r.duration:.0f}s speech={r.speech_seconds:.0f}s elapsed={r.elapsed:.1f}s xRT={r.duration / r.elapsed:.1f}", flush=True)
