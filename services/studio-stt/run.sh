#!/bin/bash
# launchd entry: keep the bearer credential out of the plist and command line.
set -eu
cd "$(dirname "$0")"
export PATH=/opt/homebrew/bin:/usr/bin:/bin
if ! ARCA_STT_TOKEN="$(< .token)" || [[ ! "$ARCA_STT_TOKEN" =~ ^[A-Za-z0-9_-]+$ ]]; then
  echo 'Studio STT needs a readable .token with one non-empty base64url or hex credential' >&2
  exit 1
fi
export ARCA_STT_TOKEN
export ARCA_STT_MODEL="${ARCA_STT_MODEL:-turbo}"
export HF_HUB_OFFLINE=1
exec ./.venv/bin/uvicorn server:app --host 127.0.0.1 --port 18090 --workers 1 --log-level warning
