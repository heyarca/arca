#!/bin/sh
# usage: direct.sh <repo> <task-id> "<prompt>"   (OUT=dir for logs, default /tmp)
set -eu
REPO=$1; ID=$2; PROMPT=$3; OUT=${OUT:-/tmp}
WT="$REPO/../wt-$ID"
git -C "$REPO" worktree add -q "$WT" -b "max/$ID"
cd "$WT"
start=$(date +%s)
claude -p "$PROMPT" --model sonnet --output-format stream-json --verbose --permission-mode bypassPermissions > "$OUT/max-spike-$ID.jsonl"
echo "elapsed=$(( $(date +%s) - start ))s lines=$(wc -l < "$OUT/max-spike-$ID.jsonl")"
git log --oneline -1
