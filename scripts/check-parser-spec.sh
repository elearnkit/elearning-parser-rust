#!/usr/bin/env bash
set -euo pipefail
spec=$(cd "${1:?Pass the spec checkout directory}" && pwd)
cd "$(dirname "$0")/.."
python3 "$spec/bindings/generate.py" rust | cmp - src/bindings.json
./scripts/build.sh
exec python3 "$spec/runner/run.py" -- ./scripts/parser-adapter.sh
