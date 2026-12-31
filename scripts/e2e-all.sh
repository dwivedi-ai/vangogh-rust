#!/bin/bash
# Run every `e2e:*` suite in apps/web/package.json (or the ones named) against a running server +
# Vite: VANGOGH_WEB_URL (default http://localhost:5191), with the engine built (pnpm build:wasm: the
# canvas has no other renderer). e2e:perf (GPU budgets) is left out: run it alone. Prints PASS/FAIL per suite and a DONE line;
# each suite's log and screenshots go to <outdir>.
#   bash scripts/e2e-all.sh /tmp/e2e            # all suites
#   bash scripts/e2e-all.sh /tmp/e2e --quick    # editor + AI smoke
#   VANGOGH_E2E_SCREENSHOTS=all bash scripts/e2e-all.sh /tmp/e2e  # include progress images
#   bash scripts/e2e-all.sh /tmp/e2e e2e:move   # some
# Start the server with --ai-demo on your own port (lane A: 7461) and Vite on 5191:
#   VANGOGH_SERVER_URL=http://127.0.0.1:7461 pnpm --filter @vangogh/web exec vite --port 5191 --strictPort
# Don't build Rust or edit web sources while it runs (load and Vite reloads cause false failures).
cd "$(dirname "$0")/../apps/web" || exit 1
export PATH=$HOME/.local/bin:$PATH VANGOGH_WEB_URL=${VANGOGH_WEB_URL:-http://localhost:5191}
export VANGOGH_E2E_SCREENSHOTS=${VANGOGH_E2E_SCREENSHOTS:-failure}
OUT=${1:-/tmp/vangogh-e2e}; (($#)) && shift
if [[ ${1:-} == --quick ]]; then
  shift
  set -- e2e:smoke e2e:ai "$@"
fi
mkdir -p "$OUT"
SUITES=${*:-$(node -e 'console.log(Object.keys(require("./package.json").scripts).filter(k=>k.startsWith("e2e:")&&k!=="e2e:perf").join(" "))')}
pass=0; fail=0; failed=""
for s in $SUITES; do
  if ! curl --silent --fail --max-time 5 --output /dev/null "$VANGOGH_WEB_URL/api/health"; then
    echo "Cannot reach the test server at $VANGOGH_WEB_URL/api/health before $s" >&2
    exit 1
  fi
  start=$SECONDS
  if timeout 600 pnpm -s run "$s" "$OUT" > "$OUT/$s.log" 2>&1; then pass=$((pass+1)); echo "PASS $s ($((SECONDS-start))s)"
  else fail=$((fail+1)); failed="$failed $s"; echo "FAIL $s: $(grep -m1 '✗\|Error' "$OUT/$s.log")"; fi
done
echo "DONE pass=$pass fail=$fail failed:$failed"
[ "$fail" = 0 ]
