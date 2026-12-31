#!/usr/bin/env bash
# Regenerate the TypeScript-facing contracts derived from Rust:
#   - packages/engine/src/generated/*.ts  (ts-rs, written by `cargo test`)
#   - packages/engine/src/generated/index.ts (barrel)
#   - packages/engine/contracts/commands.json, document.schema.json, constants.json
# With --check, fail if anything is out of date (for CI).
# --skip-tests reuses a completed cargo test --workspace run (which exports the Rust types);
# with --check, TS_RS_EXPORT_DIR must name that run's clean export directory.
set -euo pipefail
cd "$(dirname "$0")/.."
check=
scratch=
skip_tests=false
for arg in "$@"; do
  case "$arg" in
    --check) check=--check ;;
    --skip-tests) skip_tests=true ;;
    *) echo "usage: $0 [--check] [--skip-tests]" >&2; exit 2 ;;
  esac
done
gen=packages/engine/src/generated
contracts=packages/engine/contracts
# Compare fresh exports with the working sources, including untracked and
# obsolete bindings. Never overwrite a stale file while checking it.
if [[ "$check" == "--check" ]]; then
  scratch=$(mktemp -d)
  trap 'rm -rf "$scratch"' EXIT
  if [[ "$skip_tests" == false ]]; then
    export TS_RS_EXPORT_DIR="$scratch/generated"
  elif [[ -f "${TS_RS_EXPORT_DIR:-}/ClientMessage.ts" ]]; then
    cp -R "$TS_RS_EXPORT_DIR" "$scratch/generated"
  else
    echo "--check --skip-tests needs TS_RS_EXPORT_DIR: the clean export directory of that test run" >&2
    exit 2
  fi
  gen="$scratch/generated"
  contracts="$scratch/contracts"
fi
if [[ "$skip_tests" == false ]]; then
  # Only ts-rs export tests write bindings. Integration tests can start browsers.
  cargo test -q --workspace --lib export_bindings_ >/dev/null
fi
cargo build -q -p vangogh-cli
{
  echo "// Re-exports of types generated from Rust by ts-rs (\`cargo test\`). Do not edit by hand."
  for f in $(ls "$gen" | grep -v '^index.ts$' | sed 's/\.ts$//' | LC_ALL=C sort); do echo "export type { $f } from \"./$f\";"; done
} > "$gen/index.ts"
mkdir -p "$contracts"
vangogh="${CARGO_TARGET_DIR:-target}/debug/vangogh"
# Write to a temp file and move it into place: a failure never leaves an empty contract.
emit() {
  local out=$1; shift
  "$vangogh" "$@" > "$out.tmp" && mv "$out.tmp" "$out" || { rm -f "$out.tmp"; echo "failed: vangogh $*" >&2; exit 1; }
}
emit "$contracts"/commands.json commands --json
emit "$contracts"/document.schema.json schema
emit "$contracts"/constants.json constants
if [[ -n "$scratch" ]]; then
  diff -qr packages/engine/src/generated "$gen" && diff -qr packages/engine/contracts "$contracts" ||
    { echo "Generated contracts are out of date; run scripts/gen-contracts.sh" >&2; exit 1; }
fi
echo "contracts up to date"
