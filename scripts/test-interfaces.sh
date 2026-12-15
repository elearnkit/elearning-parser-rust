#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --target-dir target --release
cc -Wall -Werror -Iinclude tests/consumer.c -Ltarget/release -lelearning_parser -o target/consumer
export LD_LIBRARY_PATH="$PWD/target/release:${LD_LIBRARY_PATH:-}"
cargo build --locked --target-dir target --release --lib --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/elearning_parser.wasm
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
python3 tests/archives.py "$1" "$tmp"
node tests/browser.mjs "$tmp"
