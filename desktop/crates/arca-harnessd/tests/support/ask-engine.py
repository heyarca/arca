#!/usr/bin/env python3
"""Scripted provider peer for the real desktop-chat HTTP and stream paths."""
import datetime
import importlib.util
import json
import os
from pathlib import Path
import sqlite3
import struct
import threading

# Reuse the lifecycle fixture's bootstrap, token exchange and readiness proof.
spec = importlib.util.spec_from_file_location("peer", Path(__file__).resolve().with_name("idle-engine.py"))
peer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(peer)
thread = peer.thread
state = peer.profile
selection = {"instanceId": "codex", "model": "fixture"}
provider = {"driver": "codex", "instanceId": "codex", "displayName": "Scripted provider",
            "installed": True, "enabled": True, "status": "ready", "auth": {
                "status": "authenticated", "type": "chatgpt", "subscriptionSharing": True},
            "models": [{"slug": "fixture", "name": "Scripted", "isDefault": True}]}
def now():
    return datetime.datetime.now(datetime.timezone.utc).isoformat()

shell = {"id": thread, "title": "Field notes", "modelSelection": selection, "runtimeMode": "approval-required",
         "interactionMode": "default", "status": "idle", "projectId": "scratch", "createdAt": now(), "updatedAt": now()}
projection = {"thread": shell, "messages": [], "turnItems": [], "runs": []}
saved_projection = state / "ask-fixture.json"
if saved_projection.exists():
    projection = json.loads(saved_projection.read_text())
    shell = projection["thread"]
sessions = []
guard = threading.RLock()
sequence = 0

def snapshot():
    global sequence
    sequence += 1
    return {"kind": "snapshot", "snapshotSequence": sequence, "projection": projection}

def broadcast():
    saved_projection.write_text(json.dumps(projection))
    data = snapshot()
    for session, rid in list(sessions):
        try: session.frame({"_tag": "Chunk", "requestId": rid, "values": [data]})
        except OSError: sessions.remove((session, rid))

def complete(run, answer):
    with guard:
        projection["messages"].append({"id": "answer-" + run["id"], "runId": run["id"], "role": "assistant",
                                       "text": answer, "createdAt": now()})
        run.update(status="completed", completedAt=now())
        shell.update(status="idle", latestRunCompletedAt=now())
        for item in projection["turnItems"]:
            if item.get("type") == "subagent" and not item.get("completedAt"):
                item.update(status="completed",completedAt=now())
        broadcast()

def dispatch(request):
    if request["type"] != "message.dispatch": return
    mid = request["messageId"]
    mode = request["dispatchMode"]
    steer = mode["type"] == "steer_active"
    run_id = mode["targetRunId"] if steer else "run-" + mid
    projection["messages"].append({"id": mid, "runId": run_id, "role": "user", "text": request["text"], "createdAt": now()})
    if steer:
        projection["turnItems"].append({"id": mid, "type": "user_message", "inputIntent": "steer", "runId": run_id, "messageId": mid})
        broadcast()
        return
    run = {"id": run_id, "userMessageId": mid, "status": "running", "startedAt": now()}
    projection["runs"].append(run)
    shell.update(status="running",latestRunStartedAt=now(),latestRunCompletedAt=None)
    if request["createdBy"] == "system":
        with (state / "nudges").open("a") as log: log.write(json.dumps(request) + "\n")
        answer = "Maple. Cedar. Birch." if (state / "cap").exists() else "Willow. Also include pine: Pine."
    else:
        answer = "Maple. Cedar. Birch."
        projection["turnItems"].append({"id":"scout-"+mid,"type":"subagent","runId":run_id,"title":"Scout the forest",
           "prompt":"Scout the forest", "status":"running", "startedAt":now()})
    broadcast()
    threading.Timer(float(os.environ.get("ARCA_FIXTURE_DELAY","1.5")), complete, [run, answer]).start()

class Handler(peer.Handler):
    def do_GET(self):
        with guard:
            if self.path == "/api/orchestration/shell":
                return self.output(json.dumps({"threads":[shell]}).encode())
            if self.path == "/api/orchestration/threads/" + thread:
                return self.output(json.dumps({"projection":projection}).encode())
        super().do_GET()

    def frame(self, data):
        payload = json.dumps(data).encode()
        header = bytes([len(payload)]) if len(payload)<126 else (b"\x7e"+struct.pack("!H",len(payload)) if len(payload)<65536 else b"\x7f"+struct.pack("!Q",len(payload)))
        self.wfile.write(b"\x81"+header+payload)

    def websocket(self):
        key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        self.send_response(101)
        self.send_header("Connection","Upgrade")
        self.send_header("Upgrade","websocket")
        self.send_header("Sec-WebSocket-Accept",peer.base64.b64encode(peer.sha1(key.encode()).digest()).decode())
        self.end_headers()
        while header := self.rfile.read(2):
            if header[0] & 15 == 8: return
            size = header[1] & 127
            if size==126: size=struct.unpack("!H",self.rfile.read(2))[0]
            if size==127: size=struct.unpack("!Q",self.rfile.read(8))[0]
            mask=self.rfile.read(4)
            req=json.loads(bytes(b ^ mask[i%4] for i,b in enumerate(self.rfile.read(size))))
            with guard:
                if req.get("_tag")=="Interrupt":
                    sessions[:]=[(s,r) for s,r in sessions if s is not self or r!=req["requestId"]]
                    continue
                if "tag" not in req: continue
                rid,tag,data=req["id"],req["tag"],req.get("payload",{})
                result={}
                if tag=="server.getConfig": result={"providers":[provider],"defaultRuntimeMode":"approval-required"}
                elif tag=="projects.ensureScratch": result={"projectId":"scratch"}
                elif tag=="orchestration.subscribeThread":
                    sessions.append((self,rid))
                    self.frame({"_tag":"Chunk","requestId":rid,"values":[snapshot(),{"kind":"synchronized"}]})
                    continue
                elif tag=="orchestration.dispatchCommand": dispatch(data)
                elif tag=="orchestration.toollessTurn":
                    assert data["subscriptionOnly"] and data["toolless"] and data["instanceId"]=="codex"
                    if data["text"].startswith("Extract"):
                        words=json.loads(data["text"].split("\n",1)[1])
                        value=[part.strip() for part in words.split(";") if part.strip()]
                    elif data["text"].startswith("Check each ask"):
                        evidence=json.loads(data["text"].split("\n",1)[1])
                        answers=" ".join(evidence["answers"]).lower()
                        value=["done" if ask.split()[-1].lower() in answers else "pending" for ask in evidence["asks"]]
                    else: value=[]
                    result={"text":json.dumps(value)}
                self.frame({"_tag":"Exit","requestId":rid,"exit":{"_tag":"Success","value":result}})

db=sqlite3.connect(state/"engine/userdata/statev2.sqlite")
db.execute("CREATE TABLE IF NOT EXISTS scheduled_tasks(thread_id,enabled,next_run_at)")
db.execute("DELETE FROM scheduled_tasks")
db.execute("INSERT INTO scheduled_tasks VALUES(?,1,?)",(thread,(datetime.datetime.now(datetime.timezone.utc)+datetime.timedelta(hours=1)).isoformat()))
db.commit()
db.close()
peer.ThreadingHTTPServer(("127.0.0.1",peer.bootstrap["port"]),Handler).serve_forever()
