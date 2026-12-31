#!/usr/bin/env bash
# Exercise only a trusted, locally built archive. Never point tests at an existing project.
set -euo pipefail
cd "$(dirname "$0")/.."
target=${VANGOGH_RELEASE_DIR:-${CARGO_TARGET_DIR:-target}/release}
# The one archive there (testing needs no Rust); with several, the one for this machine.
archives=("$target"/vangogh-*.tar.gz)
if [[ ${#archives[@]} == 1 && -f ${archives[0]} ]]; then
  name=$(basename "${archives[0]}" .tar.gz)
else
  name="vangogh-$(rustc -vV | awk '/^host:/ {print $2}')"
fi
(cd "$target" && shasum -a 256 -c "$name.tar.gz.sha256")
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
tar -xzf "$target/$name.tar.gz" -C "$root"
export VANGOGH_TEST_PACKAGE="$root/$name"
(
  cd "$VANGOGH_TEST_PACKAGE"
  ./tools/claude-adapter/runtime/bin/python3 -I -B -m claude_adapter.cli serve --help >/dev/null
  ./vangogh-server --version
  ./vangogh-mcp --help >/dev/null
  pnpm native-agent --help >/dev/null
)
if [[ ${1:-} == --installed ]]; then
  node scripts/test-installed-agents.mjs
  shift
fi
bash scripts/test-project-journeys.sh "$@"
