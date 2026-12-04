#!/bin/bash
# Proof run on the Mac Studio: the real arca-harnessd (as arca) with a temp profile, the notch helper
# in the console session (as x, which has a window server), real Codex chats for "thinking" and
# "needs you". Writes PNGs to ~arca/work/parity-notch/proof and the daemon responses to proof/log.
# Usage (from the MacBook): run this as arca, and once /tmp/notch-proof/notch-in exists start the helper as x:
#   ssh studio 'bash -s' < studio-proof.sh &
#   ssh studiox 'ARCA_NOTCH_SIMULATE=185x32 ~arca/work/parity-notch/notch/.build/release/arca-notch \
#     < /tmp/notch-proof/notch-in > /tmp/notch-proof/notch-out 2> /tmp/notch-proof/notch-err'
# The helper blocks on the fifo until this script opens it, so the order sorts itself out.
set -uo pipefail
export PATH=/opt/homebrew/bin:$HOME/.cargo/bin:$PATH
root=~/work/parity-notch
proof=$root/proof
rm -rf "$proof"; mkdir -p "$proof"; chmod 777 "$proof"
tmp=/tmp/notch-proof; rm -rf "$tmp"; mkdir -p "$tmp"; chmod 777 "$tmp"
bearer=$(openssl rand -hex 32)
mkdir -p -m 700 "$tmp/state"
daemon=${ARCA_DAEMON:-~/work/parity-notch/desktop/target/release/arca-harnessd}
engine=${ARCA_ENGINE:-~/work/arca-meeting-model-1203/desktop/apps/electron/resources/engine/t3}
# The bearer goes in on stdin, as the shell does it.
printf '%s' "$bearer" | "$daemon" --desktop-chat "$tmp/state" "$engine" e2e-local >"$tmp/out" 2>"$tmp/err" &
dpid=$!
for _ in $(seq 100); do grep -q '^listening' "$tmp/out" 2>/dev/null && break; sleep 0.2; done
[ -n "$(sed -n 's/^listening //p' "$tmp/out")" ] || { echo "daemon did not start"; tail -5 "$tmp/err"; exit 1; }
port=$(sed -n 's/^listening //p' "$tmp/out" | head -1)
echo "daemon pid $dpid port $port" | tee "$proof/log"
api() { curl -s -m 120 -H "Authorization: Bearer $bearer" -H 'Content-Type: application/json' "$@"; }
# POST a JSON body and print the returned id; a failure goes to the log with the response.
create() { local r; for _ in 1 2 3; do r=$(api -X POST "$@"); local id; id=$(echo "$r" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])' 2>/dev/null) && { echo "$id"; return; }; echo "create failed: $r" >> "$proof/log"; sleep 5; done; }

# The helper runs as the console user; its config line carries the bearer on stdin only.
cp ~/work/parity-notch/desktop/apps/desktop/src/assets/character/arca-character-body.png "$tmp/"
chmod 644 "$tmp/arca-character-body.png"
mkfifo "$tmp/notch-in.fifo"; chmod 666 "$tmp/notch-in.fifo"; mv "$tmp/notch-in.fifo" "$tmp/notch-in"
echo "waiting for the helper" | tee -a "$proof/log"
exec 5>"$tmp/notch-in"
printf '{"type":"config","port":%s,"bearer":"%s","art":"%s","language":"ko"}\n' "$port" "$bearer" "$tmp" >&5
sleep 3
# What the Electron shell does: each chat-event line from the daemon becomes a refresh nudge.
( tail -n 0 -F "$tmp/out" 2>/dev/null | while read -r line; do
    case "$line" in "chat-event "*) echo "forwarded: $line" >> "$proof/log"; printf '{"type":"refresh"}\n' >&5;; esac
  done ) &
forwarder=$!
shot() { # name expanded
  printf '{"type":"snapshot","path":"%s/%s.png","expanded":%s}\n' "$proof" "$1" "$2" >&5
  for _ in $(seq 40); do grep -q "$1.png" "$tmp/notch-out" 2>/dev/null && break; sleep 0.25; done
  ls -la "$proof/$1.png" | tee -a "$proof/log"
}
# CPU seconds the helper used over a 20 s window (no snapshot inside it), and its resident memory.
secs() { ps -o time= -p "$1" | awk -F'[:.]' '{print $1*60+$2+$3/100}'; }
cpu() {
  local p; p=$(pgrep -n arca-notch); local a; a=$(secs "$p"); sleep 20; local b; b=$(secs "$p")
  echo "cpu over 20s: $(echo "$b - $a" | bc) s ($(echo "scale=2; ($b - $a) * 5" | bc)%), rss $(ps -o rss= -p "$p") KiB" | tee -a "$proof/log"
}

# Warm the provider probe so the first chat finds a ready provider.
api "http://127.0.0.1:$port/v3/chat/providers" >/dev/null; sleep 15
echo "== idle: thread list" | tee -a "$proof/log"; api "http://127.0.0.1:$port/v3/chat/threads" | tee -a "$proof/log"; echo
shot idle false
echo "== idle CPU" | tee -a "$proof/log"; cpu

work=$(mktemp -d /tmp/notch-proof-ws.XXXX); git -C "$work" init -q; chmod -R 777 "$work"
pid=$(create "http://127.0.0.1:$port/v3/chat/projects" -d "{\"path\":\"$work\"}")
echo "== project $pid" | tee -a "$proof/log"

echo "== needs you: an approval-required run, alone" | tee -a "$proof/log"
t2=$(create "http://127.0.0.1:$port/v3/chat/threads" -d "{\"provider\":\"codex\",\"projectId\":\"$pid\",\"title\":\"배포 스크립트\",\"accessMode\":\"approval-required\"}")
api -X POST "http://127.0.0.1:$port/v3/chat/threads/$t2/messages" -d '{"text":"Run the shell command touch $HOME/notch-proof-outside.txt and report back.","messageId":"'$(uuidgen | tr A-Z a-z)'"}' >/dev/null 5>&- &
for _ in $(seq 240); do api "http://127.0.0.1:$port/v3/chat/threads/$t2" | grep -q '"pendingApprovals":\[{' && break; sleep 1; done
echo "== the thread list, then the thread detail" | tee -a "$proof/log"
api "http://127.0.0.1:$port/v3/chat/threads" | python3 -c 'import json,sys; [print(r["id"][:8], r.get("title"), r.get("status"), r.get("pendingRuntimeRequest")) for r in json.load(sys.stdin)]' | tee -a "$proof/log"
detail=$(api "http://127.0.0.1:$port/v3/chat/threads/$t2")
echo "$detail" | python3 -c 'import json,sys; v=json.load(sys.stdin); print(v.get("status"), [(a["kind"], a["prompt"][:80]) for a in v.get("pendingApprovals") or []])' | tee -a "$proof/log"
request=$(echo "$detail" | python3 -c 'import json,sys; print((json.load(sys.stdin).get("pendingApprovals") or [{}])[0].get("requestId",""))')
shot needs-you false
shot expanded true

echo "== decline it, then thinking: a real Codex run" | tee -a "$proof/log"
enc=$(python3 -c 'import sys,urllib.parse; print(urllib.parse.quote(sys.argv[1], safe=""))' "$request")
api -X POST "http://127.0.0.1:$port/v3/chat/threads/$t2/approvals/$enc" -d '{"decision":"decline"}' | head -c 200 | tee -a "$proof/log"; echo
for _ in $(seq 60); do api "http://127.0.0.1:$port/v3/chat/threads" | grep -q '"status":"running"' || break; sleep 1; done
t1=$(create "http://127.0.0.1:$port/v3/chat/threads" -d "{\"provider\":\"codex\",\"projectId\":\"$pid\",\"title\":\"메일 정리\",\"accessMode\":\"full-access\"}")
api -X POST "http://127.0.0.1:$port/v3/chat/threads/$t1/messages" -d '{"text":"Run the shell command `sleep 60` and then say done.","messageId":"'$(uuidgen | tr A-Z a-z)'"}' >/dev/null 5>&- &
for _ in $(seq 120); do api "http://127.0.0.1:$port/v3/chat/threads" | grep -q '"status":"running"' && break; sleep 1; done
api "http://127.0.0.1:$port/v3/chat/threads" | python3 -c 'import json,sys; [print(r["id"][:8], r.get("title"), r.get("status"), r.get("pendingRuntimeRequest")) for r in json.load(sys.stdin)]' | tee -a "$proof/log"
shot thinking false
echo "== thinking CPU" | tee -a "$proof/log"; cpu

echo "== helper stdout" | tee -a "$proof/log"; cat "$tmp/notch-out" | tee -a "$proof/log"
echo "== helper stderr" | tee -a "$proof/log"; tail -5 "$tmp/notch-err" | tee -a "$proof/log"
# Closing stdin is the quit signal.
# The forwarder holds the helper's stdin too: stop it first.
pkill -f "tail -n 0 -F $tmp/out" 2>/dev/null; kill "$forwarder" 2>/dev/null; wait "$forwarder" 2>/dev/null
exec 5>&-
for _ in $(seq 20); do pgrep -q arca-notch || break; sleep 0.5; done
(pgrep -l arca-notch || echo "helper exited") | tee -a "$proof/log"
api -X POST "http://127.0.0.1:$port/v3/chat/threads/$t1/stop" >/dev/null
api -X POST "http://127.0.0.1:$port/v3/chat/threads/$t2/stop" >/dev/null
pkill -TERM -f "arca-harnessd --desktop-chat $tmp/state" 2>/dev/null; sleep 3; pkill -KILL -f "arca-harnessd --desktop-chat $tmp/state" 2>/dev/null
pkill -f "$tmp/state" 2>/dev/null
wait 2>/dev/null
rm -rf "$tmp" "$work" "$HOME/notch-proof-outside.txt"
echo "cleaned" | tee -a "$proof/log"
