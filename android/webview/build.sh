#!/bin/sh
set -e
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TARGET=wasm32-unknown-unknown

echo "Building felrax_core for WASM…"
cd "$ROOT"
cargo build -p felrax_core --target "$TARGET" --no-default-features --features wasm

echo "Generating JS bindings…"
WASM="$ROOT/target/$TARGET/debug/felrax_core.wasm"
OUT="$ROOT/android/webview/src/main/assets/webview"
mkdir -p "$OUT"
wasm-bindgen --target web --out-dir "$OUT" "$WASM"

echo "Building React…"
cd "$ROOT/android/webview/react"
npm install --silent
npx vite build --outDir "$OUT"

echo "Done. WASM + React in android/webview/src/main/assets/webview/"
