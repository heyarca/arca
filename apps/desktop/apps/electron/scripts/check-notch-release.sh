#!/bin/bash
set -euo pipefail
# Read to EOF so pipefail reports a failed scan as well as a forbidden hook.
if ! strings "$1" | awk '/ARCA_NOTCH_PROOF/ { found = 1 } END { exit found ? 1 : 0 }'; then
  echo "Could not verify that release arca-notch is free of the proof hook" >&2
  exit 1
fi
