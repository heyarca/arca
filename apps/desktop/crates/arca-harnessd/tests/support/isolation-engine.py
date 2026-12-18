#!/usr/bin/env python3
"""Synthetic T3 with controllable setup streams for desktop launch tests."""
import base64
from hashlib import sha1, sha256
import hmac
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import struct
import sys
from threading import Condition, Lock
from urllib.parse import parse_qs, urlsplit

bootstrap = json.loads(sys.stdin.readline())
profile = Path(bootstrap["t3Home"]).parent
plans = json.loads((profile / "launch-plans.json").read_text())
project = {"id": "fixture-project", "title": "Fixture", "workspaceRoot": str(profile / "repo"), "archivedAt": None}
existing = str(profile / "reused")
stamp = "2026-01-01T00:00:00Z"
changed = Condition()
threads = {}
launches = []
ready = set()
subscriptions = {}
dispatched = set()


def record(thread_id):
    path = profile / "isolated-threads" / thread_id
    return path.read_text() if path.exists() else None


def setup(thread_id, phase):
    thread, _ = threads[thread_id]
    return {"threadId": thread_id, "phase": phase, "startedAt": stamp,
            "endedAt": None if phase == "running" else stamp, "branch": "fixture",
            "baseRef": "main", "worktreePath": thread["worktreePath"], "setupScript": None,
            "stages": [], "error": "fixture setup failed" if phase == "failed" else None,
            "sequence": 1 if phase == "running" else 2}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_args):
        pass

    def output(self, value, status=200):
        body = json.dumps(value).encode()
        self.respond(body, status)

    def respond(self, body, status=200):
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        url = urlsplit(self.path)
        if self.headers.get("Upgrade") == "websocket":
            self.websocket()
        elif url.path == "/.well-known/t3/desktop-readiness":
            challenge = parse_qs(url.query)["challenge"][0]
            self.respond(hmac.new(bootstrap["desktopReadinessSecret"].encode(),
                                  ("t3-desktop-readiness:" + challenge).encode(), sha256).hexdigest().encode())
        elif url.path == "/api/orchestration/shell":
            with changed:
                self.output({"projects": [project], "threads": [t for t, _ in threads.values()]})
        elif url.path.startswith("/api/orchestration/threads/"):
            thread_id = url.path.rsplit("/", 1)[1]
            with changed:
                if thread_id not in threads:
                    self.output(None, 404)
                else:
                    self.output({"snapshotSequence": 1, "projection": {"thread": threads[thread_id][0], "messages": [], "runs": []}})
        elif url.path.startswith("/fixture/ready/"):
            number = int(url.path.rsplit("/", 1)[1])
            with changed:
                # Signal only after the running chunk has been put on the wire.
                if not changed.wait_for(lambda: number in ready, timeout=30):
                    self.output(None, 404)
                    return
                self.output(launches[number])
        elif url.path == "/fixture/dispatched":
            with changed:
                if not changed.wait_for(lambda: len(dispatched) == len(launches), timeout=30):
                    self.output(None, 404)
                    return
                self.output(sorted(dispatched))
        else:
            self.output(None, 404)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path == "/oauth/token":
            self.output({"access_token": "fixture"})
        elif self.path.startswith("/fixture/finish/"):
            number = int(self.path.rsplit("/", 1)[1])
            phase = json.loads(body)
            with changed:
                thread_id = launches[number]
                for chunk, exit_request in subscriptions.get(thread_id, {}).values():
                    if phase == "close":
                        exit_request(None)
                    else:
                        chunk(setup(thread_id, phase))
                self.output(None)
        elif self.path.startswith("/fixture/path/"):
            thread_id = self.path.rsplit("/", 1)[1]
            with changed:
                threads[thread_id][0]["worktreePath"] = json.loads(body)
                self.output(None)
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
        active = {}
        try:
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
                if len(raw) != size:
                    return
                request = json.loads(bytes(b ^ mask[i % 4] for i, b in enumerate(raw)))
                with changed:
                    if request["_tag"] == "Request":
                        self.rpc(request, active)
                    elif request["_tag"] == "Interrupt":
                        self.unsubscribe(active, request["requestId"])
        finally:
            with changed:
                for request_id in list(active):
                    self.unsubscribe(active, request_id)

    def unsubscribe(self, active, request_id):
        if request_id in active:
            thread_id = active.pop(request_id)
            subscriptions[thread_id].pop((self, request_id), None)

    def frame(self, request_id, **frame):
        data = json.dumps({"requestId": request_id, **frame}).encode()
        size = bytes([len(data)]) if len(data) < 126 else b"\x7e" + struct.pack("!H", len(data))
        with self.writes:
            self.wfile.write(b"\x81" + size + data)

    def rpc(self, request, active):
        request_id, tag, payload = (request[k] for k in ("id", "tag", "payload"))
        thread_id = payload.get("threadId")
        event = {"tag": tag, "payload": payload}
        if tag == "orchestration.launchThread":
            event["record"] = record(thread_id)
        if tag == "worktreeSetup.cancel":
            event["records"] = [record(t) for t in launches]
        with (profile / "engine-requests.jsonl").open("a") as log:
            log.write(json.dumps(event) + "\n")

        def chunk(value):
            self.frame(request_id, _tag="Chunk", values=[value])

        def succeed(value):
            self.frame(request_id, _tag="Exit", exit={"_tag": "Success", "value": value})

        def fail(message):
            self.frame(request_id, _tag="Exit", exit={"_tag": "Failure", "cause": [
                {"_tag": "Fail", "error": {"_tag": "FixtureError", "message": message}}]})

        if tag == "projects.ensureScratch":
            succeed({"projectId": "scratch"})
        elif tag == "server.getConfig":
            succeed({"providers": [{"instanceId": "fixture", "driver": "codex", "enabled": True,
                      "installed": True, "status": "ready", "auth": {"status": "authenticated",
                      "type": "chatgpt", "subscriptionSharing": True}, "models": [
                          {"slug": "fixture-model", "name": "Fixture", "isDefault": True}]}], "settings": {}})
        elif tag == "vcs.listRefs":
            assert payload["cwd"] == project["workspaceRoot"] and payload["refKind"] == "local", payload
            succeed({"refs": [{"name": "reused", "isRemote": False, "worktreePath": existing},
                              {"name": "main", "isRemote": False, "worktreePath": str(profile / "root-alias")}]})
        elif tag == "orchestration.launchThread":
            index = len(launches)
            launches.append(thread_id)
            # Unexpected launches are still observable (for example on the unpatched baseline).
            plan = plans[index] if index < len(plans) else {}
            strategy = payload["workspaceStrategy"]
            assert "initialMessage" not in payload, payload
            if strategy["type"] == "worktree":
                path = str(profile / f"checkout-{index}")
                Path(path).mkdir()
            elif strategy["type"] == "existing_worktree":
                assert strategy["worktreePath"] in (existing, str(profile / "root-alias")), strategy
                path = plan.get("projectedPath", strategy["worktreePath"])
                if path is not None:
                    path = str(profile / path)
            else:
                assert strategy["type"] == "root", strategy
                path = None
            thread = {"id": thread_id, "worktreePath": path, "archivedAt": None, "createdAt": stamp,
                      **{k: payload[k] for k in ("title", "projectId", "modelSelection", "runtimeMode", "interactionMode")}}
            threads[thread_id] = (thread, plan)
            if plan.get("launchError"):
                fail("fixture launch acknowledgement failed")
            else:
                projection = None if plan.get("missingProjection") else {"thread": thread, "messages": [], "runs": []}
                succeed({"threadId": thread_id, "projection": projection, "resumed": False})
        elif tag == "subscribeWorktreeSetup":
            active[request_id] = thread_id
            subscriptions.setdefault(thread_id, {})[self, request_id] = (chunk, succeed)
            chunk(setup(thread_id, "running"))
            ready.add(launches.index(thread_id))
            changed.notify_all()
        elif tag == "subscribeTerminalMetadata":
            chunk({"type": "snapshot", "terminals": []})
        elif tag == "orchestration.subscribeThread":
            if payload.get("requestCompletionMarker"):
                chunk({"kind": "synchronized"})
        elif tag == "worktreeSetup.cancel":
            if threads[thread_id][1].get("cleanupError"):
                fail("fixture setup cancel failed")
            else:
                succeed({"cancelled": True})
        elif tag == "orchestration.dispatchCommand":
            if payload["type"] == "thread.delete":
                if threads[thread_id][1].get("cleanupError"):
                    fail("fixture thread delete failed")
                    return
                if not payload.get("onlyIfUnused") or thread_id not in dispatched:
                    del threads[thread_id]
            elif payload["type"] == "message.dispatch":
                dispatched.add(thread_id)
                changed.notify_all()
            succeed({"sequence": 2})
        else:
            fail("unexpected fixture RPC: " + tag)


server = ThreadingHTTPServer(("127.0.0.1", bootstrap["port"]), Handler)
(profile / "engine-port").write_text(str(bootstrap["port"]))
server.serve_forever()
