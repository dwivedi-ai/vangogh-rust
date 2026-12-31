#!/usr/bin/env bash
# Build the browser engine (crates/vangogh-wasm) with Emscripten and copy it into the web app
# (apps/web/public/engine/, gitignored). Needs emsdk (see README.md § Quick start).
#   scripts/build-wasm.sh           # build + copy
#   scripts/build-wasm.sh --check   # only type-check the engine for the browser target (fast once
#                                   # a build has run: it reuses the release Skia build); run it
#                                   # after any vangogh-render/vangogh-wasm change, cfg-gated code breaks there
# Honours CARGO_TARGET_DIR.
set -euo pipefail
cd "$(dirname "$0")/.."
EMSDK_DIR="${EMSDK:-$HOME/emsdk}"
# shellcheck disable=SC1091
source "$EMSDK_DIR/emsdk_env.sh" > /dev/null 2>&1
export EMCC_CFLAGS="${EMCC_CFLAGS:--s ERROR_ON_UNDEFINED_SYMBOLS=0 -s MAX_WEBGL_VERSION=2}"
if [ "${1:-}" = "--check" ]; then
  exec cargo check --release -p vangogh-wasm --target wasm32-unknown-emscripten
fi
cargo build --release -p vangogh-wasm --target wasm32-unknown-emscripten
source scripts/build-editor.sh
build=${CARGO_TARGET_DIR:-target}/wasm32-unknown-emscripten/release
out=apps/web/public/engine
mkdir -p "$out"
staging=$(mktemp -d "$PWD/$out/.build.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT
cp "$build/vangogh-engine.js" "$build/vangogh_engine.wasm" "$staging/"
publish_engine "$out" "$staging" vangogh_engine.wasm vangogh-engine.js
ls -la "$out/"
