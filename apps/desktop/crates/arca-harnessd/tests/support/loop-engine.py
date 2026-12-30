#!/usr/bin/env python3
"""A stateful synthetic T3 for the agent loop's tests.

The test writes `fixture.json` into the profile: the time, the providers, the projects and the
rules that say what a model answers. Threads are saved after every change, so a second engine on
the same profile finds them, with the turns that were running cut off, as after a crash.

A rule is the first whose `when` is in the prompt (in a chat: in the person's words, without the
context before them). Its fields:
  via       "call" (without tools) or "thread"; both when absent
  hold      wait until this file exists in the profile
  tools     work items to report before the answer
  approval  ask for this command first and wait for the decision
  commit    make a commit with this message in the thread's worktree
  file      save a file with this name in the thread's folder
  fail      end with this error instead of an answer
  reply     the answer
"""
import base64
from datetime import datetime, timezone
from hashlib import sha1, sha256
import hmac
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import struct
import subprocess
import sys
from threading import Lock, RLock, Thread
import time
from urllib.parse import parse_qs, urlsplit

bootstrap = json.loads(sys.stdin.readline())
profile = Path(bootstrap["t3Home"]).parent
saved = profile / "engine-state.json"
lock = RLock()
state = json.loads(saved.read_text()) if saved.exists() else {"threads": {}, "count": 0}
threads = state["threads"]
events = {}
watchers = {}
BUSY = ("preparing", "queued", "starting", "running", "waiting")


def fixture():
    return json.loads((profile / "fixture.json").read_text())


def number():
    state["count"] += 1
    return state["count"]


def stamp():
    ms = fixture()["now"] + number()
    at = datetime.fromtimestamp(ms // 1000, timezone.utc)
    return at.strftime("%Y-%m-%dT%H:%M:%S") + f".{ms % 1000:03}Z"


def save():
    temp = saved.with_suffix(".tmp")
    temp.write_text(json.dumps(state))
    temp.replace(saved)


def emit(thread_id, kind, payload):
    """Tells everyone who follows the thread. Call with the lock held."""
    event = {"kind": "event", "sequence": number(), "event": {
        "id": f"e{state['count']}", "threadId": thread_id, "occurredAt": stamp(), "type": kind,
        "runId": payload.get("runId"), "payload": json.loads(json.dumps(payload))}}
    events.setdefault(thread_id, []).append(event)
    save()
    for tell in list(watchers.get(thread_id, {}).values()):
        tell(event)


def find(rows, key, value):
    return next((row for row in rows if row.get(key) == value), None)


def rule_for(text, via, provider=None):
    for rule in fixture().get("rules", []):
        if (rule["when"] in text and rule.get("via", via) == via
                and rule.get("provider", provider) == provider):
            return rule
    # Background jobs that read a turn for asks and memory find nothing.
    return {"reply": "{}" if "one JSON object only" in text else "OK."}


def wait_for(name, going):
    while not (profile / name).exists() and going():
        time.sleep(0.01)


def start_run(thread_id, message_id, text, **extra):
    thread = threads[thread_id]
    run = {"id": f"run:{number()}", "userMessageId": message_id, "status": "running",
           "ordinal": len(thread["runs"]) + 1, "requestedAt": stamp(), "startedAt": stamp(),
           "completedAt": None, **extra}
    thread["runs"].append(run)
    begin(thread_id, run, text)
    return run


def begin(thread_id, run, text):
    message = find(threads[thread_id]["messages"], "id", run["userMessageId"])
    if message:
        message["runId"] = run["id"]
    emit(thread_id, "run.created", run)
    Thread(target=perform, args=(thread_id, run["id"], text), daemon=True).start()


def end_run(thread_id, run, status):
    run.update(status=status, completedAt=stamp())
    threads[thread_id]["thread"]["updatedAt"] = run["completedAt"]
    emit(thread_id, "run.updated", run)
    waiting = find(threads[thread_id]["runs"], "status", "queued")
    if waiting:
        waiting.update(status="running", startedAt=stamp())
        message = find(threads[thread_id]["messages"], "id", waiting["userMessageId"])
        begin(thread_id, waiting, message["text"])


def perform(thread_id, run_id, text):
    def current():
        thread = threads.get(thread_id)
        run = thread and find(thread["runs"], "id", run_id)
        return run if run and run["status"] == "running" else None

    def item(fields):
        row = {"id": f"item:{number()}", "runId": run_id, **fields}
        threads[thread_id]["turnItems"].append(row)
        emit(thread_id, "turn-item.updated", row)
        return row

    rule = rule_for(text.split("</arca-context>")[-1], "thread",
                    threads[thread_id]["thread"]["modelSelection"]["instanceId"])
    if "hold" in rule:
        wait_for(rule["hold"], current)
    with lock:
        if not current():
            return
        for tool in rule.get("tools", []):
            item(tool)
    if "approval" in rule:
        with lock:
            request = {"id": f"request:{number()}", "runId": run_id, "kind": "command_approval",
                       "status": "pending", "responseCapability": {"type": "live"}}
            threads[thread_id]["runtimeRequests"].append(request)
            emit(thread_id, "runtime-request.created", request)
        while request["status"] == "pending" and current():
            time.sleep(0.01)
        with lock:
            if not current():
                return
            allowed = request["decision"] != "decline"
            item({"type": "command_execution", "input": rule["approval"],
                  "status": "completed" if allowed else "declined"})
    if "commit" in rule:
        folder = threads[thread_id]["thread"]["worktreePath"]
        subprocess.run(["git", "-C", folder, "-c", "user.name=t", "-c", "user.email=t@t.invalid",
                        "commit", "-q", "--allow-empty", "-m", rule["commit"]], check=True)
    if "file" in rule:
        (Path(threads[thread_id]["thread"]["worktreePath"]) / rule["file"]).write_text("a,b\n1,2\n")
    with lock:
        run = current()
        if not run:
            return
        if "fail" in rule:
            item({"type": "error", "status": "failed", "failure": {"message": rule["fail"]}})
            end_run(thread_id, run, "failed")
            return
        reply = {"id": f"reply:{number()}", "runId": run_id, "role": "assistant",
                 "text": rule["reply"], "createdAt": stamp(), "updatedAt": stamp()}
        threads[thread_id]["messages"].append(reply)
        emit(thread_id, "message.updated", reply)
        end_run(thread_id, run, "completed")


def dispatch(command):
    thread = threads[command["threadId"]]
    messages, runs = thread["messages"], thread["runs"]
    if find(messages, "id", command["messageId"]):
        return
    message = {"id": command["messageId"], "role": "user", "text": command["text"], "runId": None,
               "createdBy": command["createdBy"], "creationSource": command["creationSource"],
               "attachments": command["attachments"], "createdAt": stamp(), "updatedAt": stamp()}
    messages.append(message)
    active = find(runs, "status", "running")
    if command["dispatchMode"]["type"] == "queue_after_active" and active:
        if command.get("deliveryIntent") == "auto":
            message["runId"] = active["id"]
            row = {"id": f"item:{number()}", "runId": active["id"], "type": "user_message",
                   "messageId": message["id"], "inputIntent": "steer"}
            thread["turnItems"].append(row)
            emit(command["threadId"], "turn-item.updated", row)
            return
        run = {"id": f"run:{number()}", "userMessageId": message["id"], "status": "queued",
               "ordinal": len(runs) + 1, "requestedAt": stamp(), "startedAt": None, "completedAt": None}
        message["runId"] = run["id"]
        runs.append(run)
        emit(command["threadId"], "run.created", run)
    else:
        start_run(command["threadId"], message["id"], message["text"])


def stop_run(thread_id, run_id, asked):
    thread = threads.get(thread_id)
    run = thread and find(thread["runs"], "id", run_id)
    if run and run["status"] in BUSY:
        if asked:
            thread["turnItems"].append({"id": f"item:{number()}", "runId": run_id,
                                        "type": "run_interrupt_request"})
        end_run(thread_id, run, "interrupted")


def launch(payload):
    strategy = payload["workspaceStrategy"]
    path = None
    if payload["projectId"] == "scratch":
        path = profile / "scratch" / str(number())
        path.mkdir(parents=True)
        path = str(path)
    if strategy["type"] == "worktree":
        project = find(fixture()["projects"], "id", payload["projectId"])
        path = str(profile / f"checkout-{number()}")
        subprocess.run(["git", "-C", project["workspaceRoot"], "worktree", "add", "-q", "-b",
                        f"arca/{state['count']}", path, strategy["baseRef"]], check=True)
    at = stamp()
    thread = {"id": payload["threadId"], "worktreePath": path, "archivedAt": None, "createdAt": at,
              "updatedAt": at, "createdBy": "user", "lineage": {},
              **{k: payload[k] for k in ("title", "projectId", "modelSelection", "runtimeMode",
                                         "interactionMode")}}
    threads[payload["threadId"]] = {"thread": thread, "messages": [], "runs": [], "turnItems": [],
                                    "runtimeRequests": []}
    save()


def matches(query):
    """The newest message of each thread with these words, in the whole stored text like the real one."""
    words = query.lower().split()
    rows = []
    for thread_id, entry in threads.items():
        said = (m for m in reversed(entry["messages"]) if all(w in m["text"].lower() for w in words))
        for m in list(said)[:1]:
            rows.append({"threadId": thread_id, "messageId": m["id"], "source": m["role"],
                         "snippet": m["text"][:238], "messageCreatedAt": m["createdAt"]})
    return rows


def shell_row(entry):
    runs, messages = entry["runs"], entry["messages"]
    last = runs[-1] if runs else None
    row = dict(entry["thread"], status="idle", visibleItemCount=len(messages),
               latestRunId=last and last["id"])
    if last:
        row.update(status=last["status"], latestRunCompletedAt=last["completedAt"],
                   latestRunStartedAt=last["startedAt"], latestRunRequestedAt=last["requestedAt"])
    if messages:
        row["latestVisibleMessage"] = {k: messages[-1][k] for k in ("text", "role")}
    return row


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_args):
        pass

    def respond(self, body, status=200):
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def output(self, value, status=200):
        self.respond(json.dumps(value).encode(), status)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.output({"access_token": "fixture"})

    def do_GET(self):
        url = urlsplit(self.path)
        if self.headers.get("Upgrade") == "websocket":
            self.websocket()
        elif url.path == "/.well-known/t3/desktop-readiness":
            challenge = parse_qs(url.query)["challenge"][0]
            self.respond(hmac.new(bootstrap["desktopReadinessSecret"].encode(),
                                  ("t3-desktop-readiness:" + challenge).encode(), sha256).hexdigest().encode())
        elif url.path == "/api/orchestration/shell":
            with lock:
                self.output({"projects": [{"archivedAt": None, **p} for p in fixture()["projects"]],
                             "threads": [shell_row(t) for t in threads.values()]})
        else:
            snapshot = fixture().get("snapshot")
            if snapshot:
                (profile / "entered-snapshot").touch()
                if snapshot == "fail":
                    return self.output(None, 503)
                wait_for(snapshot, lambda: True)
            with lock:
                entry = threads.get(url.path.rsplit("/", 1)[1])
                if entry:
                    self.output({"snapshotSequence": state["count"], "projection": entry})
                else:
                    self.output(None, 404)

    def websocket(self):
        key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        self.send_response(101)
        self.send_header("Connection", "Upgrade")
        self.send_header("Upgrade", "websocket")
        self.send_header("Sec-WebSocket-Accept", base64.b64encode(sha1(key.encode()).digest()).decode())
        self.end_headers()
        self.close_connection = True
        self.writes = Lock()
        while header := self.rfile.read(2):
            size = header[1] & 127
            if size == 126:
                size = struct.unpack("!H", self.rfile.read(2))[0]
            elif size == 127:
                size = struct.unpack("!Q", self.rfile.read(8))[0]
            if header[0] & 15 == 8:
                return
            mask = self.rfile.read(4)
            raw = self.rfile.read(size)
            request = json.loads(bytes(b ^ mask[i % 4] for i, b in enumerate(raw)))
            if request["_tag"] == "Request":
                # A held call must not keep the others from being answered.
                Thread(target=self.rpc, args=(request,), daemon=True).start()
            elif request["_tag"] == "Interrupt":
                with lock:
                    for tells in watchers.values():
                        tells.pop((id(self), request["requestId"]), None)

    def frame(self, request_id, **frame):
        data = json.dumps({"requestId": request_id, **frame}).encode()
        if len(data) < 126:
            size = bytes([len(data)])
        elif len(data) < 1 << 16:
            size = b"\x7e" + struct.pack("!H", len(data))
        else:
            size = b"\x7f" + struct.pack("!Q", len(data))
        try:
            with self.writes:
                self.wfile.write(b"\x81" + size + data)
        except OSError:
            pass

    def rpc(self, request):
        request_id, tag, payload = (request[k] for k in ("id", "tag", "payload"))

        def chunk(value):
            self.frame(request_id, _tag="Chunk", values=[value])

        def succeed(value):
            self.frame(request_id, _tag="Exit", exit={"_tag": "Success", "value": value})

        def fail(message):
            self.frame(request_id, _tag="Exit", exit={"_tag": "Failure", "cause": [
                {"_tag": "Fail", "error": {"_tag": "FixtureError", "message": message}}]})

        with lock:
            with (profile / "engine-requests.jsonl").open("a") as log:
                log.write(json.dumps({"tag": tag, "payload": payload}) + "\n")
        kind = payload.get("type") if tag == "orchestration.dispatchCommand" else tag
        selection = payload.get("modelSelection", {})
        for rejection in fixture().get("reject", []):
            if kind == rejection["kind"] and selection.get("instanceId") == rejection["provider"]:
                fail(rejection["message"])
                return
        hold = fixture().get("holdSubscribe") if tag == "orchestration.subscribeThread" else None
        if hold:
            (profile / ("entered-" + hold)).touch()
            wait_for(hold, lambda: True)
        if tag == "orchestration.toollessTurn":
            rule = rule_for(payload["text"], "call", payload["instanceId"])
            if "hold" in rule:
                (profile / ("entered-" + rule["hold"])).touch()
                wait_for(rule["hold"], lambda: True)
            if "fail" in rule:
                fail(rule["fail"])
            else:
                succeed({"text": rule["reply"]})
            return
        if tag == "orchestration.dispatchCommand" and payload.get("type") == "message.dispatch":
            held = fixture().get("holdDispatch")
            if held and held["when"] in payload.get("text", ""):
                (profile / ("entered-" + held["file"])).touch()
                wait_for(held["file"], lambda: True)
        try:
            self.answer(tag, payload, request_id, chunk, succeed, fail)
        except Exception as error:
            # A broken fixture fails its test at once instead of leaving it waiting.
            fail(f"fixture {tag}: {error!r}")

    def answer(self, tag, payload, request_id, chunk, succeed, fail):
        with lock:
            if tag == "projects.ensureScratch":
                succeed({"projectId": "scratch"})
            elif tag == "server.getConfig":
                succeed({"providers": fixture()["providers"], "settings": {}})
            elif tag == "orchestration.searchThreads":
                succeed({"matches": matches(payload["query"])})
            elif tag == "orchestration.launchThread":
                launch(payload)
                succeed({"threadId": payload["threadId"], "resumed": False,
                         "projection": threads[payload["threadId"]]})
            elif tag == "subscribeWorktreeSetup":
                chunk({"phase": "done", "worktreePath": threads[payload["threadId"]]["thread"]["worktreePath"]})
            elif tag == "orchestration.subscribeThread":
                thread_id = payload["threadId"]
                if payload.get("afterSequence") is None:
                    chunk({"kind": "snapshot", "snapshotSequence": state["count"],
                           "projection": threads[thread_id]})
                else:
                    for event in events.get(thread_id, []):
                        if event["sequence"] > payload["afterSequence"]:
                            chunk(event)
                chunk({"kind": "synchronized"})
                watchers.setdefault(thread_id, {})[id(self), request_id] = chunk
            elif tag == "orchestration.forceStopThread":
                stop_run(payload["threadId"], payload["runId"], True)
                succeed(None)
            elif tag == "orchestration.dispatchCommand":
                self.order(payload)
                succeed({"sequence": number()})
            else:
                fail("unexpected fixture RPC: " + tag)

    def order(self, payload):
        kind = payload["type"]
        entry = threads.get(payload["threadId"])
        if kind == "message.dispatch":
            dispatch(payload)
        elif kind == "thread.delete":
            threads.pop(payload["threadId"], None)
            save()
        elif kind == "queued-run.edit":
            run = find(entry["runs"], "id", payload["runId"])
            find(entry["messages"], "id", run["userMessageId"])["text"] = payload["text"]
            save()
        elif kind == "run.interrupt":
            stop_run(payload["threadId"], payload["runId"], True)
        elif kind == "runtime-request.respond":
            request = find(entry["runtimeRequests"], "id", payload["requestId"])
            if request["status"] == "pending":
                request.update(status="resolved", decision=payload["decision"])
                emit(payload["threadId"], "runtime-request.updated", request)
        elif kind == "thread.model-selection.set":
            entry["thread"]["modelSelection"] = payload["modelSelection"]
        elif kind == "thread.runtime-mode.set":
            entry["thread"]["runtimeMode"] = payload["runtimeMode"]


def recover():
    """What a stopped engine had running is cut off, and goes on by itself if the fixture says so."""
    for thread_id, entry in threads.items():
        for run in [r for r in entry["runs"] if r["status"] == "running"]:
            run.update(status="interrupted", completedAt=stamp())
            if fixture().get("goesOn"):
                message = find(entry["messages"], "id", run["userMessageId"])
                again = f"message:restart-continuation:{run['id']}"
                entry["messages"].append({"id": again, "role": "user", "runId": None,
                                          "text": "Continue where you left off.", "attachments": [],
                                          "createdBy": "agent", "creationSource": "server",
                                          "createdAt": stamp(), "updatedAt": stamp()})
                start_run(thread_id, again, message["text"], restartContinuationOfRunId=run["id"])


with lock:
    recover()
ThreadingHTTPServer(("127.0.0.1", bootstrap["port"]), Handler).serve_forever()
