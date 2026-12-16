#!/usr/bin/env bash
set -euo pipefail
spec=$(cd "${1:?Pass the spec checkout directory}" && pwd)
cd "$(dirname "$0")/.."
if [[ -f "$spec/bindings/elements.py" ]]; then
  python3 "$spec/bindings/elements.py" rust | diff -u src/elements.json -
fi
python3 "$spec/bindings/generate.py" rust | cmp - src/bindings.json
./scripts/build.sh
if [[ -f "$spec/runner/capabilities.py" ]]; then
  cargo build --locked --target-dir target --example capability_adapter
  python3 "$spec/runner/capabilities.py" target/debug/examples/capability_adapter
fi
# Older spec revisions predate the storage profile.
if [[ -f "$spec/runner/storage.py" ]]; then
  cargo build --locked --target-dir target --example storage_adapter
  python3 "$spec/runner/storage.py" target/debug/examples/storage_adapter
fi
exec python3 "$spec/runner/run.py" -- ./scripts/parser-adapter.sh
