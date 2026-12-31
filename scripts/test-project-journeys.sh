#!/usr/bin/env bash
# Requires the debug server, web dependencies, layout and WASM (see README).
# Offline, exclusive temporary directories, no live provider settings.
# Runs the browser suites on its own demo server. Pass e2e: names to run only those.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(mktemp -d "${TMPDIR:-/tmp}/vg-journey.XXXXXXXX")
# Supply the extracted package folder to test the shipped HTTP server directly.
server_bin="${CARGO_TARGET_DIR:-target}/debug/vangogh-server"
if [[ -n ${VANGOGH_TEST_PACKAGE:-} ]]; then server_bin="$VANGOGH_TEST_PACKAGE/vangogh-server"; fi
[[ -x "$server_bin" && -x crates/vangogh-server/tests/support/codex.py ]] || {
  echo "Build vangogh-server and check the executable test peer" >&2
  exit 1
}
mkdir "$root"/{bin,user}
ln -s "$PWD/crates/vangogh-server/tests/support/codex.py" "$root/bin/codex"
unset VANGOGH_HOST VANGOGH_ANTHROPIC_API_KEY VANGOGH_AI_MODEL VANGOGH_AI_EFFORT VANGOGH_ADAPTER_URL VANGOGH_ADAPTER_KEY VANGOGH_ADAPTER_DIR ANTHROPIC_API_KEY VANGOGH_AI_DEMO
export CODEX_HOME="$root/user" CLAUDE_CONFIG_DIR="$root/user"
export PATH="$root/bin:$PATH"
read -r web_port port < <(python3 - <<'PY'
import socket
with socket.socket() as a, socket.socket() as b:
    for sock in a, b:
        sock.bind(("127.0.0.1", 0))
    print(a.getsockname()[1], b.getsockname()[1])
PY
)
export VANGOGH_WEB_URL=http://127.0.0.1:$web_port VANGOGH_SERVER_URL=http://127.0.0.1:$port
cleanup() {
  if [[ -n ${server:-} ]]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
  fi
  if [[ -n ${web:-} ]]; then
    kill "$web" 2>/dev/null || true
    wait "$web" 2>/dev/null || true
  fi
  if [[ ${passed:-} == yes ]]; then rm -rf "$root"; else echo "Journey logs in $root" >&2; fi
}
trap cleanup EXIT
if [[ -n ${VANGOGH_TEST_PACKAGE:-} ]]; then
  export VANGOGH_WEB_URL="$VANGOGH_SERVER_URL"
else
  # Use the same isolated API proxy when exercising the minified build.
  vite=()
  if [[ ${VANGOGH_TEST_PREVIEW:-} == 1 ]]; then
    vite=(preview)
    if [[ -n ${VANGOGH_WEB_DIST:-} ]]; then vite+=(--outDir "$(realpath "$VANGOGH_WEB_DIST")"); fi
  fi
  (cd apps/web && exec node node_modules/vite/bin/vite.js "${vite[@]}" --host 127.0.0.1 --port "$web_port" --strictPort) >"$root/vite.log" 2>&1 &
  web=$!
fi
mkdir "$root/demo"
"$server_bin" --workspace "$root/demo" --user-dir "$root/user" --port "$port" --ai-demo >"$root/demo.log" 2>&1 &
server=$!
ready=
for _ in {1..240}; do
  kill -0 "$server" || exit 1
  if [[ -n ${web:-} ]]; then kill -0 "$web" || exit 1; fi
  if curl -fsS --max-time 2 "$VANGOGH_WEB_URL/api/workspace/settings" 2>/dev/null |
    python3 -c 'import json,sys; sys.exit(json.load(sys.stdin)["root"] != sys.argv[1])' "$root/demo" 2>/dev/null; then
    ready=yes
    break
  fi
  sleep .25
done
[[ $ready == yes ]] || { echo "The test server did not start" >&2; exit 1; }
bash scripts/e2e-all.sh "$root/results" "$@"
passed=yes
