#!/bin/sh
# usage: SURFACE=chat|terminal OUT=dir orca.sh <repo-path> <task-name> "<prompt>"
# Deviations from the plan's script (found by running it against Orca 1.4.251):
#  - `orca repo add --json` nests the id at .result.repo.id (top-level .id is the request id)
#  - `orca terminal wait` takes --timeout-ms (not --timeout) and only works on --surface terminal
#  - the handle is at .result.launch.outcome.handle; default surface is a structured chat session
#    which has no `orca` command to read or wait on it, so completion is polled from git instead
set -eu
REPO=$1; NAME=$2; PROMPT=$3; OUT=${OUT:-/tmp}; SURFACE=${SURFACE:-terminal}
RID=$(orca repo add --path "$REPO" --kind git --json | python3 -c 'import json,sys;print(json.load(sys.stdin)["result"]["repo"]["id"])')
start=$(date +%s)
J=$(orca worktree create --repo "id:$RID" --name "$NAME" --agent claude --surface "$SURFACE" --prompt "$PROMPT" --json)
echo "$J" > "$OUT/max-spike-orca-$NAME.json"
WT=$(echo "$J" | python3 -c 'import json,sys;print(json.load(sys.stdin)["result"]["worktree"]["path"])')
H=$(echo "$J" | python3 -c 'import json,sys;print(json.load(sys.stdin)["result"]["launch"]["outcome"]["handle"])')
echo "worktree=$WT handle=$H"
# neither surface has a reliable wait: `terminal wait --for tui-idle` timed out (600s) on a finished
# claude TUI in the spike. Poll for a new commit instead (prompt 3 never commits: cap at 90s).
n=0
while [ "$(git -C "$WT" rev-list --count HEAD)" = 1 ] && [ $n -lt 45 ]; do sleep 2; n=$((n+1)); done
echo "elapsed=$(( $(date +%s) - start ))s"
git -C "$WT" log --oneline -1
