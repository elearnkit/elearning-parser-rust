#!/usr/bin/env bash
set -euo pipefail
spec=$(cd "${1:?Pass the spec checkout directory}" && pwd)
cd "$(dirname "$0")/.."
if [[ -f "$spec/bindings/elements.py" ]]; then
  python3 "$spec/bindings/elements.py" rust | diff -u src/elements.json -
fi
python3 "$spec/bindings/generate.py" rust | cmp - src/bindings.json
./scripts/build.sh
exec python3 "$spec/runner/run.py" -- ./scripts/parser-adapter.sh
