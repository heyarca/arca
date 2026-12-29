#!/usr/bin/env python3
"""Private fake T3 process for the desktop daemon lifecycle tests."""
import base64
from hashlib import sha1, sha256
import hmac
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import struct
import sys
from threading import Event
from time import sleep
from urllib.parse import parse_qs, urlsplit

bootstrap = json.loads(sys.stdin.readline())
profile = Path(bootstrap["t3Home"]).parent
thread = "a" * 64


def stall(phase):
    if (profile / ("stall-" + phase)).exists():
        (profile / ("waiting-" + phase)).write_text(str(os.getpid()))
        if phase == "readiness":
            while (profile / "stall-readiness").exists():
                sleep(0.01)
        else:
            Event().wait()


class Handler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def output(self, value):
        self.send_response(200)
        self.send_header("Content-Length", str(len(value)))
        self.end_headers()
        self.wfile.write(value)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.output(b'{"access_token":"fixture"}')

    def do_GET(self):
        url = urlsplit(self.path)
        if self.headers.get("Upgrade") == "websocket":
            self.websocket()
        elif url.path == "/.well-known/t3/desktop-readiness":
            stall("readiness")
            challenge = parse_qs(url.query)["challenge"][0]
            self.output(hmac.new(bootstrap["desktopReadinessSecret"].encode(),
                                 ("t3-desktop-readiness:" + challenge).encode(), sha256).hexdigest().encode())
        elif url.path == "/api/orchestration/shell":
            self.output(json.dumps({"threads": [{"id": thread, "title": "Idle test"}]}).encode())
        elif url.path == "/api/orchestration/threads/" + thread:
            self.output(json.dumps({"projection": {"thread": {"id": thread, "title": "Idle test"}}}).encode())
        else:
            self.send_error(404)

    def websocket(self):
        key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        self.send_response(101)
        self.send_header("Connection", "Upgrade")
        self.send_header("Upgrade", "websocket")
        self.send_header("Sec-WebSocket-Accept", base64.b64encode(sha1(key.encode()).digest()).decode())
        self.end_headers()
        while header := self.rfile.read(2):
            size = header[1] & 127
            if size == 126:
                size = struct.unpack("!H", self.rfile.read(2))[0]
            if header[0] & 15 == 8:
                return
            mask = self.rfile.read(4)
            payload = bytes(b ^ mask[i % 4] for i, b in enumerate(self.rfile.read(size)))
            request = json.loads(payload)
            tag = request.get("tag")
            if tag == "subscribeTerminalMetadata":
                terminals = [{"status": "running"}] if (profile / "pty").exists() else []
                frame = {"_tag": "Chunk", "requestId": request["id"],
                         "values": [{"type": "snapshot", "terminals": terminals}]}
            elif tag == "projects.ensureScratch":
                frame = {"_tag": "Exit", "requestId": request["id"],
                         "exit": {"_tag": "Success", "value": {"projectId": "scratch"}}}
            elif tag == "server.getConfig":
                stall("catalog")
                frame = {"_tag": "Exit", "requestId": request["id"],
                         "exit": {"_tag": "Success", "value": {"providers": [], "settings": {}}}}
            else:
                continue
            data = json.dumps(frame).encode()
            size = bytes([len(data)]) if len(data) < 126 else b"\x7e" + struct.pack("!H", len(data))
            self.wfile.write(b"\x81" + size + data)


ThreadingHTTPServer(("127.0.0.1", bootstrap["port"]), Handler).serve_forever()
