#!/usr/bin/env bash
# Build a self-contained editor and local API. No account, registry publication or project access.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( $# )) && [[ $# != 1 || $1 != --reuse-engines ]]; then
  echo "usage: $0 [--reuse-engines]" >&2
  exit 2
fi
source scripts/build-editor.sh
build_editor release "$@"
bash scripts/bundle-size.sh --check
cargo build --locked --release --features vangogh-server/bundled-web -p vangogh-server -p vangogh-mcp
bash scripts/package-release.sh
