#!/bin/bash
# Verify this checkout's apps/desktop/ on the Mac Studio (the MacBook has no node_modules and must stay quiet).
# Usage: apps/desktop/scripts/studio-verify.sh <name> [vitest filter...]
# Runs: pnpm install, typecheck (desktop + electron), eslint, vitest, cargo test arca-harnessd.
set -euo pipefail
name=${1:?name}; shift || true
here="$(cd "$(dirname "$0")/.." && pwd)"
rsync -a --delete --exclude node_modules --exclude target --exclude release --exclude dist "$here/" "studio:work/parity-$name/desktop/"
ssh studio "bash -s" -- "$name" "$@" <<'EOF'
set -uo pipefail
export PATH=/opt/homebrew/bin:$HOME/.cargo/bin:$PATH
name=$1; shift
cd ~/work/parity-$name/desktop
[ -d target ] || cp -c -R ~/work/arca-app-preview/desktop/target ./target 2>/dev/null || true
fail=0
step() { echo "== $1"; shift; if ! "$@" > /tmp/parity-$name.step.log 2>&1; then tail -40 /tmp/parity-$name.step.log; fail=1; echo "FAIL"; else echo ok; fi; }
step install pnpm install --frozen-lockfile --prefer-offline --config.engine-strict=false
step typecheck-desktop pnpm -C apps/desktop exec tsc --noEmit
step typecheck-electron pnpm -C apps/electron exec tsc --noEmit
step lint-desktop pnpm -C apps/desktop exec eslint . --max-warnings 0
step lint-electron pnpm -C apps/electron exec eslint . --max-warnings 0
step vitest-desktop pnpm -C apps/desktop exec vitest run "$@"
step vitest-electron pnpm -C apps/electron exec vitest run
step cargo-test cargo test --release -p arca-harnessd --locked
grep -E "Tests +[0-9]|test result" /tmp/parity-$name.step.log | tail -3
exit $fail
EOF
