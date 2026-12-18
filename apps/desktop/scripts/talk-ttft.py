"""Measure Talk first-text latency on macOS using an isolated bundled engine."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import secrets
import signal
import sqlite3
import subprocess
import tempfile
import time
import urllib.request
import uuid

PROMPTS = {"ko": "오늘 오후에 뭐 하면 좋을까?", "en": "What should I focus on this afternoon?"}
FULL = ("Respond in the same language as the latest user message: English gets English, Korean gets Korean. "
        "This overrides any reply-language, honorific or name preference from memory files, hooks or earlier context. "
        "Do not address the user by a name or title they did not use in this chat.")


def process_table():
    rows = subprocess.check_output(["ps", "-axo", "pid=,ppid=,time=,lstart="], text=True)
    processes = {}
    for row in rows.splitlines():
        pid, parent, stamp, started = row.split(None, 3)
        seconds = 0.
        for field in stamp.split(":"):
            seconds = 60 * seconds + float(field)
        processes[int(pid)] = (int(parent), started, seconds)
    return processes


def descendants(root):
    # T3's resource monitor has its own process group but belongs to this daemon.
    rows = process_table()
    owned = {root} if root in rows else set()
    while True:
        children = {pid for pid, (parent, _, _) in rows.items() if parent in owned}
        if children <= owned:
            return {pid: rows[pid] for pid in owned}
        owned.update(children)


def idle_cpu(root):
    time.sleep(10)
    start = time.monotonic()
    before = descendants(root)
    time.sleep(30)
    after = descendants(root)
    elapsed = time.monotonic() - start
    assert before and before.keys() == after.keys()
    assert all(after[k][1] == row[1] for k, row in before.items())
    used = sum(after[k][2] - row[2] for k, row in before.items())
    print(json.dumps(dict(idle_cpu_percent=round(100 * used/elapsed, 3),
                          seconds=round(elapsed, 3), processes=len(before))), flush=True)


@contextlib.contextmanager
def daemon(args):
    with tempfile.TemporaryDirectory(dir=args.state_root, prefix="sample-") as directory:
        profile = Path(directory)
        project = profile / "projects"
        project.mkdir()
        (project / "AGENTS.md").write_text("This is a disposable benchmark project. Carry out requested file edits and report the result briefly.\n")
        settings = profile / "engine/userdata/settings.json"
        settings.parent.mkdir(parents=True)
        rule = FULL
        launch = "-c model_provider=openai -c forced_login_method=chatgpt -c 'developer_instructions=" + json.dumps(rule) + "'"
        settings.write_text(json.dumps({"providerInstances": {
            "codex": {"driver": "codex", "config": {
                "setupMode": "existing", "binaryPath": str(args.codex), "launchArgs": launch}},
            "claudeAgent": {"driver": "claudeAgent", "enabled": False}},
            "continueThreadsAfterServerUpdate": False, "autoResumeLimitedThreads": False}))
        secret = secrets.token_hex(32)
        child = subprocess.Popen([args.resources / "harnessd/arca-harnessd", "--desktop-chat", profile,
                                  args.resources / "engine/t3", "bench"], cwd=project, start_new_session=True,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        try:
            child.stdin.write(secret.encode())
            child.stdin.close()
            tag, port_text = child.stdout.readline().split()
            port = int(port_text)
            if tag != b"listening" or port == 8787:
                raise RuntimeError("Unexpected benchmark listener")
            def request(path, body=None):
                data = None if body is None else json.dumps(body).encode()
                return urllib.request.urlopen(urllib.request.Request(
                    f"http://127.0.0.1:{port}/v3/chat/{path}", data=data,
                    headers={"Authorization": "Bearer " + secret, "Content-Type": "application/json"}), timeout=90)
            def call(path, body=None):
                with request(path, body) as response:
                    return json.load(response)
            for _ in range(24):
                catalog = call("providers")
                if any(p["driver"] == "codex" and p.get("models") and
                       p.get("auth", {}).get("status") == "authenticated" and
                       p["auth"].get("type") == "chatgpt" and not p["auth"].get("endpoint") and
                       not (p.get("usageLimits") or {}).get("unavailable") for p in catalog["providers"]):
                    break
                time.sleep(.5)
            else:
                raise RuntimeError("Native ChatGPT subscription unavailable")
            yield request, call, call("projects", {"path": str(project)})["id"], profile, child.pid
        finally:
            owned = descendants(child.pid)
            child.terminate()
            try:
                child.wait(6)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
            for sig in (signal.SIGTERM, signal.SIGKILL):
                remaining = {pid for pid, row in process_table().items() if pid in owned and row[1] == owned[pid][1]}
                if not remaining:
                    break
                for pid in remaining:
                    try:
                        os.kill(pid, sig)
                    except ProcessLookupError:
                        pass
                time.sleep(1)
            if any(pid in owned and row[1] == owned[pid][1] for pid, row in process_table().items()):
                raise RuntimeError("Isolated daemon descendant still active")


def events(response):
    name = None
    for raw in response:
        line = raw.decode().strip()
        if line.startswith("event:"):
            name = line[6:].strip()
        elif line.startswith("data:"):
            yield name, json.loads(line[5:])


def conversation(request, session, text):
    start = time.monotonic()
    first = None
    with request(f"talk/sessions/{session}/messages", {"text": text}) as response:
        for name, value in events(response):
            if name == "text" and value.strip() and first is None:
                first = time.monotonic() - start
            if name == "work":
                assert first is None
                return name, round(time.monotonic() - start, 3)
            if name == "done" and first is not None:
                return name, round(first, 3)
    raise RuntimeError("No completed voice reply")


def run(args):
    with daemon(args) as (request, call, project, profile, pid):
        for repetition in range(1, 4):
            for lang in (("ko", "en") if repetition != 2 else ("en", "ko")):
                start = time.monotonic()
                ready = call("talk/sessions", {})
                sid = ready["id"]
                print(json.dumps(dict(warmup=ready["warmup"], seconds=round(time.monotonic()-start, 3))), flush=True)
                try:
                    for turn in range(1, 4):
                        outcome, ttft = conversation(request, sid, PROMPTS[lang])
                        assert outcome == "done"
                        print(json.dumps(dict(repetition=repetition, language=lang, turn=turn, ttft=ttft)), flush=True)
                    assert call("threads") == []
                    if repetition == 1 and lang == "ko":
                        idle_cpu(pid)
                    if repetition == 3 and lang == "en":
                        selection = dict(provider="codex", model="gpt-5.6-sol", reasoningLevel="medium", subscriptionOnly=True)
                        thread = call("threads", dict(selection, projectId=project, title="Voice handoff", workspace="folder"))
                        text = "Create a new file called talk-handoff.txt containing the word ready in the current project."
                        kind, decision = conversation(request, sid, text)
                        assert kind == "work"
                        mid = str(uuid.uuid4())
                        with request(f"threads/{thread['id']}/messages", dict(text=text, messageId=mid, selection={"subscriptionOnly": True})) as stream:
                            reply = next(value["markdown"] for event, value in events(stream) if event == "done")
                        detail = call(f"threads/{thread['id']}")
                        assert detail["projectId"] == project and detail["model"] == selection["model"]
                        assert (profile/"projects/talk-handoff.txt").read_text().strip() == "ready"
                        with sqlite3.connect(profile/"engine/userdata/statev2.sqlite") as db:
                            runs = db.execute("""SELECT json_extract(payload_json,'$.modelSelection.model'),
                                json_extract(payload_json,'$.modelSelection.options[0].value'), status
                                FROM orchestration_v2_projection_runs""").fetchall()
                        assert runs == [("gpt-5.6-sol", "medium", "completed")], runs
                        with request(f"talk/sessions/{sid}/messages", {"text": reply[-1900:], "summaryLanguage": "en"}) as stream:
                            frames = list(events(stream))
                        assert frames[-1][0] == "done"
                        summary = "".join(value for event, value in frames if event == "text").strip()
                        assert summary and ("ready" in summary.lower() or "file" in summary.lower()), summary
                        print(json.dumps(dict(handoff=kind, summary=summary, decision_s=decision, project=project, thread=thread["id"], runs=runs, file="ready")), flush=True)
                finally:
                    call(f"talk/sessions/{sid}/close", {})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--resources", required=True, type=Path)
    parser.add_argument("--state-root", required=True, type=Path)
    parser.add_argument("--codex", required=True, type=Path)
    args = parser.parse_args()
    args.resources = args.resources.resolve(strict=True)
    args.state_root = args.state_root.resolve(strict=True)
    run(args)
