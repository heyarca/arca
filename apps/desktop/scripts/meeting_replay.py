"""Run public or synthetic WAV fixtures through the private Mac meeting daemon.

Requires staged local engines. Creates a fresh profile per input. Never points
at an existing account, enables note generation, or downloads a model.
"""
import argparse
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import secrets
import select
import struct
import subprocess
import tempfile
import time
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener
from uuid import UUID, uuid4
import wave


MODEL = "large-v3-turbo-q5_0.bin"
MODEL_HASH = "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"


def check_model(path):
    digest = sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    if digest.hexdigest() != MODEL_HASH:
        raise ValueError("Expected the pinned Whisper large-v3-turbo q5_0 model")


def paths(wav, root):
    stem = wav.stem
    return root / (stem + ".result.json"), root / (stem.removesuffix(".Mix-Headset") + ".old.spans")


def plan(inputs, root):
    jobs, seen = [], set()
    for wav in inputs:
        if not wav.is_file() or wav.suffix.lower() != ".wav" or wav.stat().st_size > 128 * 1024 * 1024:
            raise ValueError("Expected a mono 16 kHz PCM16 WAV of up to 128 MiB")
        result, baseline = paths(wav, root)
        for path in [result, baseline]:
            if path.name.casefold() in seen:
                raise ValueError("Duplicate output name")
            seen.add(path.name.casefold())
            if os.path.lexists(path):
                raise FileExistsError(path)
        jobs.append((wav.resolve(), result, baseline))
    return jobs


def plan_pairs(inputs, root):
    jobs, seen = [], set()
    for mic in inputs:
        stem = mic.name.removesuffix("-mic.wav")
        system = mic.with_name(stem + "-system.wav")
        if (not stem or stem == mic.name or not mic.is_file() or not system.is_file()
                or stem.casefold() in seen):
            raise ValueError("Expected distinct <stem>-mic.wav and <stem>-system.wav pairs")
        seen.add(stem.casefold())
        dest = root / (stem + ".result.json")
        if os.path.lexists(dest):
            raise FileExistsError(dest)
        jobs.append((mic, system, dest))
    return jobs


def caf_bytes(path):
    if path.stat().st_size > 128 * 1024 * 1024:
        raise ValueError("Expected at most 128 MiB per channel")
    with wave.open(str(path), "rb") as src:
        if src.getparams()[:3] != (1, 2, 16000) or src.getcomptype() != "NONE":
            raise ValueError("Expected a mono 16 kHz PCM16 WAV")
        frames = src.readframes(src.getnframes())
        if not frames or len(frames) != 2 * src.getnframes():
            raise ValueError("Empty or truncated WAV")
    # Mirror arca-audio/src/caf.rs. PCM bytes stay little-endian.
    return (b"caff\0\1\0\0desc" + struct.pack(">Qd4sIIIII", 32, 16000., b"lpcm", 2, 2, 1, 1, 16)
            + b"data" + struct.pack(">qI", -1, 0) + frames)


def stage_pair(state, mic, system):
    mid = str(uuid4())
    session = state
    for name in ("recordings", "owners", "desktop", "sessions", mid):
        session = session / name
        session.mkdir(mode=0o700, exist_ok=name != mid)
    (session / "session.json").write_bytes(b'{"formatVersion":1,"owner":"desktop"}')
    (session / "microphone.caf").write_bytes(caf_bytes(mic))
    (session / "systemAudio.caf").write_bytes(caf_bytes(system))
    (session / "finished").write_bytes(b"arca-audio-v1\n")
    return mid


def write_result(path, data):
    # Publish only complete UTF-8 JSON, without replacing an earlier run.
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, encoding="utf-8") as temp:
        json.dump(data, temp, ensure_ascii=False)
        temp.flush()
        os.link(temp.name, path)


def port(line):
    match = re.fullmatch(rb"listening ([0-9]{1,5})\n", line)
    if not match or not 0 < int(match[1]) <= 65535:
        raise ValueError("Expected a local daemon listening port")
    return int(match[1])


def daemon_port(pipe, timeout=30):
    deadline = time.monotonic() + timeout
    line = bytearray()
    while len(line) < 64:
        delay = deadline - time.monotonic()
        if delay <= 0 or not select.select([pipe], [], [], delay)[0]:
            raise TimeoutError("Daemon did not report a port")
        byte = os.read(pipe.fileno(), 1)
        line.extend(byte)
        if not byte or byte == b"\n":
            break
    return port(bytes(line))


def environment(folder):
    return dict(PATH="/usr/bin:/bin:/usr/sbin:/sbin", HOME=str(folder), TMPDIR=str(folder), LANG="en_US.UTF-8")


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


@contextmanager
def isolated_daemon(folder, daemon, bundle, model):
    (folder / "state").mkdir()
    (folder / "speech-models").mkdir()
    (folder / "speech-models" / MODEL).symlink_to(model)
    # The daemon locates bundled speech helpers relative to the engine path.
    # Do not select a real chat provider for transcription-only evaluation.
    command = [daemon, "--desktop-chat", folder / "state", bundle / "engine/no-engine", "local"]
    with subprocess.Popen(command, env=environment(folder), cwd=folder, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as proc:
        try:
            bearer = secrets.token_hex(32)
            proc.stdin.write(bearer.encode())
            proc.stdin.close()
            origin = f"http://127.0.0.1:{daemon_port(proc.stdout)}/v3/meetings/"
            opener = build_opener(ProxyHandler({}), NoRedirect())

            def request(path, data=None, mime="application/json"):
                headers = {"Authorization": "Bearer " + bearer, "Content-Type": mime}
                with opener.open(Request(origin + path, data, headers), timeout=30) as response:
                    return json.load(response)

            if request("settings", b'{"disabled":true}').get("disabled") is not True:
                raise ValueError("Could not disable automatic notes")
            yield request
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()


def validate(result, expected_id):
    m = result.get("meeting") or {}
    speakers = result.get("speakers") or {}
    if (m.get("id") != expected_id or m.get("phase") != "transcriptReady"
            or m.get("transcription") != "local" or m.get("notes") is not None or m.get("error")
            or not m.get("segments") or speakers.get("resplit") != "ready"
            or len(speakers.get("turns", [])) != len(m["segments"])):
        raise ValueError("Expected a complete local transcript and the bundled speaker engine")
    # Older builds did not return a completion marker. A numbered turn is
    # positive evidence of separation, but an unlabelled run may have failed.
    labelled = any(r.get("speakerNumber") is not None for r in m["segments"])
    if not labelled and speakers.get("analysis") not in ("complete", "noVoices"):
        raise ValueError("Speaker pass did not complete")


def transcribe(request, wav, timeout):
    path = "import?date=2025-11-05&timezone=Asia%2FSeoul&transcription=local"
    mid = str(UUID(request(path, wav.read_bytes(), "audio/wav")))
    return wait_for_transcript(request, mid, timeout)


def wait_for_transcript(request, mid, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = request(mid)
        phase = result["meeting"]["phase"]
        if phase in ("complete", "failed") or (
            phase == "transcriptReady" and (result.get("speakers") or {}).get("resplit") != "processing"
        ):
            validate(result, mid)
            return result
        time.sleep(0.2)
    raise TimeoutError("Transcription timed out")


def spans(raw):
    rows = json.loads(raw)
    if not isinstance(rows, list) or not all(
        isinstance(row, dict) and isinstance(row.get("voice"), str) and row["voice"]
        and type(row.get("startMs")) is int and type(row.get("endMs")) is int
        and 0 <= row["startMs"] < row["endMs"] for row in rows
    ):
        raise ValueError("Invalid baseline spans")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--daemon", type=Path, required=True)
    parser.add_argument("--bundle", type=Path, required=True, help="Resources with whisper/ and speaker-diarizer/")
    parser.add_argument("--model", type=Path, required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--baseline", type=Path, help="Original arca-speaker-diarizer executable for mono WAVs")
    mode.add_argument("--paired", action="store_true", help="Replay <stem>-mic.wav with its sibling <stem>-system.wav")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=1200, help="Seconds per stage per recording")
    parser.add_argument("inputs", type=Path, nargs="+")
    args = parser.parse_args()
    bundle, daemon, model = (p.resolve(strict=True) for p in (args.bundle, args.daemon, args.model))
    jobs = plan_pairs(args.inputs, args.out) if args.paired else plan(args.inputs, args.out)
    executables = [daemon, bundle / "whisper/whisper-cli", bundle / "speaker-diarizer/arca-speaker-diarizer"]
    if args.baseline:
        baseline = args.baseline.resolve(strict=True)
        executables.append(baseline)
    for exe in executables:
        if not exe.is_file() or not os.access(exe, os.X_OK):
            parser.error(f"Missing executable: {exe}")
    check_model(model)
    args.out.mkdir(parents=True, exist_ok=True, mode=0o700)
    for i, job in enumerate(jobs, start=1):
        started = time.monotonic()
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            if args.paired:
                mic, system, dest = job
                with isolated_daemon(folder, daemon, bundle, model) as request:
                    mid = stage_pair(folder / "state", mic, system)
                    recovered = request("capture/recover", b'{"date":"2025-11-05","timezone":"Asia/Seoul","transcription":"local"}')
                    if recovered != mid:
                        raise ValueError("Unexpected recording selected for recovery")
                    result = wait_for_transcript(request, mid, args.timeout)
            else:
                wav, dest, old = job
                baseline_spans = spans(subprocess.run(
                    [baseline, bundle / "speaker-diarizer/models", wav], env=environment(folder),
                    cwd=folder, check=True, capture_output=True, timeout=args.timeout,
                ).stdout)
                with isolated_daemon(folder, daemon, bundle, model) as request:
                    result = transcribe(request, wav, args.timeout)
                write_result(old, baseline_spans)
        rows = result["meeting"]["segments"]
        count = sum(r.get("speakerNumber") is not None for r in rows)
        write_result(dest, result)
        print(f"{i}/{len(jobs)}  {len(rows)} turns, {count} labelled, {time.monotonic() - started:.2f}s", flush=True)


if __name__ == "__main__":
    main()
