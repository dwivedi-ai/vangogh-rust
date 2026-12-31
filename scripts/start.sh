#!/usr/bin/env bash
# One local origin, no development sandbox, interactive launcher or Vite server.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/build-editor.sh
build_editor start
exec cargo run --locked -p vangogh-server --features bundled-web -- "$@"
