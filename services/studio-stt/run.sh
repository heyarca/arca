#!/bin/bash
# launchd entry: reads the bearer token from a 0600 file so it never sits in the plist.
cd "$(dirname "$0")"
export PATH=/opt/homebrew/bin:/usr/bin:/bin
export ARCA_STT_TOKEN="$(cat "$HOME/work/arca-stt/.token")"
export ARCA_STT_MODEL="${ARCA_STT_MODEL:-turbo}"
export HF_HUB_OFFLINE=1
exec ./.venv/bin/uvicorn server:app --host 127.0.0.1 --port 18090 --workers 1 --log-level warning
