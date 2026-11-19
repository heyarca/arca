#!/bin/sh
# Prepare a local worktree only. Start any agent yourself after reviewing the task and permissions.
set -eu
if [ "$#" -ne 2 ]; then
  echo "usage: $0 <trusted-repository> <task-id>" >&2
  exit 2
fi
REPO=$(cd "$1" && pwd -P)
ID=$2
case "$ID" in
  ''|*[!a-zA-Z0-9_-]*) echo "invalid task id" >&2; exit 2 ;;
esac
WT="$(dirname "$REPO")/wt-$ID"
git -C "$REPO" -c core.hooksPath=/dev/null worktree add -q -b "max/$ID" "$WT"
printf 'Worktree: %s\nReview the task, then start an interactive session there if needed.\n' "$WT"
