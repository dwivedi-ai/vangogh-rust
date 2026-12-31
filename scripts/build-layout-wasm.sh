#!/usr/bin/env bash
# The browser's auto-layout module (crates/vangogh-layout-web → apps/web/public/layout/): the same
# layout pass as the server, for live previews while dragging and scrubbing (TODO P4.4).
# Rebuild after changing vangogh-layout, vangogh-doc's layout pass or the node schema.
set -euo pipefail
cd "$(dirname "$0")/.."
out=apps/web/public/layout
source scripts/build-editor.sh
mkdir -p "$out"
staging=$(mktemp -d "$PWD/$out/.build.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT
wasm-pack build crates/vangogh-layout-web --profile wasm-layout --target web --out-dir "$staging" --out-name vangogh_layout --no-pack --no-typescript "$@"
publish_engine "$out" "$staging" vangogh_layout_bg.wasm vangogh_layout.js
ls -l "$out"/*.wasm
