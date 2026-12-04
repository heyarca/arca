#!/bin/bash
# Proof run for the meeting prompt and snapshots on the Mac Studio console (user x, which has a
# window server). A tiny fake daemon answers the routes the helper reads; a file stands in for the
# microphone list (ARCA_NOTCH_FAKE_MIC). Writes PNGs and the fake daemon's log to $proof.
# Usage: ssh studiox 'bash -s' < meeting-proof.sh   (the helper built at $bin)
set -uo pipefail
bin=${ARCA_NOTCH_BIN:-/Users/arca/work/meeting-listen-prompt/desktop/apps/notch/.build/release/arca-notch}
art=${ARCA_NOTCH_ART:-/Users/arca/work/meeting-listen-prompt/desktop/apps/desktop/src/assets/character}
proof=/tmp/meeting-proof
rm -rf "$proof"; mkdir -p "$proof"
mic="$proof/mic"; : > "$mic"
state="$proof/recording"; echo idle > "$state"
port=47911
python3 - "$port" "$state" "$proof/daemon.log" <<'PY' &
import json, sys, time
from http.server import BaseHTTPRequestHandler, HTTPServer
port, state, log = int(sys.argv[1]), sys.argv[2], sys.argv[3]
start = time.time()
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def reply(self, value, code=200):
        body = json.dumps(value).encode()
        self.send_response(code); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        self.reply([] if self.path in ("/v3/chat/threads", "/v3/meetings/recent", "/v3/chat/asks") else {"ownerId": "me", "promises": []})
    def do_POST(self):
        length = int(self.headers.get("content-length") or 0); body = self.rfile.read(length)
        with open(log, "a") as f: f.write(f"{self.path} {len(body)}\n")
        if self.path == "/v3/meetings/capture/status":
            live = open(state).read().strip() == "recording"
            return self.reply({"phase": "recording" if live else "idle", "elapsedMs": int((time.time() - start) * 1000) if live else 0,
                               "sessionId": "s1" if live else None, "recoverable": False})
        if self.path == "/v3/meetings/capture/snapshot":
            return self.reply({"id": "s1", "atMs": 1000})
        self.reply({})
HTTPServer(("127.0.0.1", port), H).serve_forever()
PY
fake=$!
sleep 1
fifo="$proof/in"; mkfifo "$fifo"
ARCA_NOTCH_SIMULATE=185x32 ARCA_NOTCH_FAKE_MIC="$mic" "$bin" < "$fifo" > "$proof/out" 2> "$proof/err" &
helper=$!
exec 5>"$fifo"
printf '{"type":"config","port":%s,"bearer":"proof","art":"%s","language":"%s"}\n' "$port" "$art" "${LANG_CODE:-ko}" >&5
shot() { # name expanded
  printf '{"type":"snapshot","path":"%s/%s.png","expanded":%s}\n' "$proof" "$1" "$2" >&5
  for _ in $(seq 40); do grep -q "$1.png" "$proof/out" 2>/dev/null && break; sleep 0.25; done
  ls -la "$proof/$1.png" 2>&1
}
sleep 4                                    # the first look learns that nothing is in a call
echo "com.apple.FaceTime" > "$mic"         # FaceTime takes the microphone: a call started
sleep 5
shot prompt false
echo "== stdout"; cat "$proof/out"
printf '{"type":"ask-meetings","value":false}\n' >&5
sleep 1
shot prompt-off false                      # the setting turned off hides the question
# The person said yes (the shell started the recording): the band shows the timer.
echo recording > "$state"
printf '{"type":"refresh"}\n' >&5
sleep 6
shot recording false
shot recording-open true
echo "== screen recording allowed for this process: $(swift -e 'import CoreGraphics; print(CGPreflightScreenCaptureAccess())' 2>/dev/null)"
echo "== fake daemon"; cat "$proof/daemon.log" | sort | uniq -c
exec 5>&-
sleep 1; kill "$helper" "$fake" 2>/dev/null; wait 2>/dev/null
echo done
