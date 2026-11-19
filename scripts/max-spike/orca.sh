#!/bin/sh
# Watch an existing worktree. This does not dispatch an agent or submit a prompt.
set -eu
if [ "$#" -ne 1 ]; then
  echo "usage: $0 <existing-worktree>" >&2
  exit 2
fi
WT=$1
BASE=$(git -C "$WT" rev-parse --verify HEAD)
printf 'Watching %s from %s. Submit work in the interactive session yourself.\n' "$WT" "$BASE"
n=0
while [ "$n" -lt 45 ]; do
  sleep 2
  HEAD=$(git -C "$WT" rev-parse --verify HEAD)
  if [ "$HEAD" != "$BASE" ]; then
    git -C "$WT" log --oneline -1 "$HEAD"
    exit 0
  fi
  n=$((n+1))
done
echo "No new commit after 90 seconds." >&2
exit 1
