#!/usr/bin/env bash
# The Phase 5 gate (docs/PHASE5_GATE.md § 5) as one reproducible command: every exit check in
# order, each one's log in <logdir>, and the numbers in <logdir>/gate-results.md. Holds the heavy lock
# for the whole run (other e2e runs and builds wait); starts and stops its own release server, Vite
# (for e2e) and `vite preview` (for e2e:perf) on its own ports.
#   bash scripts/gate.sh                 # everything but the live AI evals
#   bash scripts/gate.sh --live          # + the live evals (real Claude calls: configured billing)
#   bash scripts/gate.sh --only e2e      # steps whose name contains "e2e" (for re-running one)
# Env: GATE_PORT (server, 7490), GATE_WEB_PORT (Vite, 5240), GATE_PREVIEW_PORT (preview, 5241),
# GATE_LOGS (/tmp/vangogh-gate), VANGOGH_ADAPTER_URL/VANGOGH_ADAPTER_KEY (live evals; default: a
# claude-adapter this script starts from tools/claude-adapter on GATE_ADAPTER_PORT, 7491).
# Run it on an otherwise idle machine. A failed step doesn't stop the run; the exit code is 1 if any did.
set -uo pipefail
cd "$(dirname "$0")/.."
ROOT=$(pwd)

if [[ -z "${GATE_LOCKED:-}" ]]; then
  mkdir -p ~/.cache
  GATE_LOCKED=1 exec flock ~/.cache/vangogh-heavy.lock "$0" "$@"
fi

LIVE=0
ONLY=""
while [[ $# -gt 0 ]]; do
  case $1 in
    --live) LIVE=1 ;;
    --only) ONLY=$2; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

export PATH=$HOME/.local/bin:$PATH
PORT=${GATE_PORT:-7490}
WEB_PORT=${GATE_WEB_PORT:-5240}
PREVIEW_PORT=${GATE_PREVIEW_PORT:-5241}
ADAPTER_PORT=${GATE_ADAPTER_PORT:-7491}
LOGS=${GATE_LOGS:-/tmp/vangogh-gate}
OUT="$LOGS/gate-results.md"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
DIRTY=$(git diff --quiet HEAD -- . || echo " (with uncommitted changes)")
mkdir -p "$LOGS" || exit 1
GATE_TMP=$(mktemp -d "${TMPDIR:-/tmp}/vangogh-gate.XXXXXXXX") || exit 1
WS=$(cd "$GATE_TMP" && pwd -P)/workspace

pids=()
cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  wait 2>/dev/null
  # After the server has stopped (it may still write), and on every exit: each run's workspace is ~75 MB of /tmp.
  rm -rf "$GATE_TMP"
}
trap cleanup EXIT
mkdir "$WS" "$GATE_TMP/user" || exit 1

rows=()
failed=0
# step <name> <summary command> -- <command...>: runs the command (log in $LOGS/<name>.log),
# then the summary command on that log for the numbers column.
step() {
  local name=$1 summarize=$2
  shift 3
  if [[ -n "$ONLY" && "$name" != *"$ONLY"* ]]; then return; fi
  local log="$LOGS/$name.log" start end status numbers
  echo "▶ $name"
  start=$(date +%s)
  "$@" > "$log" 2>&1
  status=$?
  end=$(date +%s)
  numbers=$(eval "$summarize" < "$log" 2>/dev/null | tr '\n' ' ' | sed 's/|/\\|/g; s/ *$//')
  if [[ $status -eq 0 ]]; then
    rows+=("| $name | ✅ pass | ${numbers:--} | $((end - start)) s |")
    echo "  pass ${numbers}"
  else
    failed=1
    rows+=("| $name | ❌ FAIL (exit $status) | ${numbers:--} | $((end - start)) s |")
    echo "  FAIL (exit $status; log $log)"
  fi
}

# Summaries: the numbers each check prints.
CARGO_COUNT='awk "/test result/{p+=\$4; f+=\$6} END{print p \" passed, \" f \" failed\"}"'
VITEST_COUNT='grep -E "^ +Tests " | sed -E "s/\x1b\[[0-9;]*m//g; s/ +Tests +//" | paste -sd ";" -'
E2E_COUNT='grep "^DONE" | sed "s/DONE //"'
LAST='tail -n 1'

# A live eval: its JSON on stdout; fails when a case fails (or, with --max-ms, takes longer).
eval_run() {
  local max=0 args=()
  while [[ $# -gt 0 ]]; do
    if [[ $1 == --max-ms ]]; then max=$2; shift 2; else args+=("$1"); shift; fi
  done
  local json status
  json=$("$TARGET/debug/vangogh" eval --json "${args[@]}")
  status=$?
  echo "$json"
  [[ $status -eq 0 ]] || return $status
  python3 -c 'import json,sys; r=json.load(sys.stdin); r=r["results"] if isinstance(r,dict) else r; m=int(sys.argv[1]); sys.exit(0 if all(c["passed"] and (m==0 or c["durationMs"]<m) for c in r) else 1)' "$max" <<< "$json"
}

# Pass count, first-try tool success and durations of an eval's JSON.
eval_summary() {
  python3 -c '
import json, sys
r = json.load(sys.stdin)
r = r["results"] if isinstance(r, dict) else r
calls = sum(c["toolCalls"] for c in r); bad = sum(c["failedCalls"] for c in r)
ms = sorted(c["durationMs"] for c in r)
dur = ", ".join(f"{m/1000:.1f} s" for m in ms) if len(r) < 4 else f"median {ms[len(ms)//2]/1000:.1f} s, max {ms[-1]/1000:.1f} s"
passed = sum(1 for c in r if c["passed"])
print(f"{passed}/{len(r)} passed; first-try tool calls {100*(calls-bad)/max(calls,1):.1f}%; {dur}")'
}

# A port collision with a running editor must never target its projects.
wait_workspace() {
  local url=$1 pid=$2
  for _ in {1..120}; do
    kill -0 "$pid" 2>/dev/null || return 1
    if curl -fsS --max-time 2 "$url/api/workspace/settings?storage=false" 2>/dev/null |
      python3 -c 'import json,sys; sys.exit(json.load(sys.stdin)["root"] != sys.argv[1])' "$WS" 2>/dev/null; then
      return 0
    fi
    sleep .25
  done
  return 1
}

start_stack() {
  cargo build -q --release -p vangogh-server || return 1
  # Full runs just built the frontend. A filtered browser run also needs current source in dist.
  if [[ -n "$ONLY" ]]; then
    pnpm --filter @vangogh/web build > "$LOGS/web-build-stack.log" 2>&1 || return 1
  fi
  "$TARGET/release/vangogh-server" --workspace "$WS" --user-dir "$GATE_TMP/user" --host 127.0.0.1 --port "$PORT" --ai-demo > "$LOGS/server.log" 2>&1 &
  pids+=($!)
  wait_workspace "http://127.0.0.1:$PORT" "$!" || return 1
  (cd apps/web && VANGOGH_SERVER_URL=http://127.0.0.1:$PORT exec node node_modules/vite/bin/vite.js --port "$WEB_PORT" --strictPort) > "$LOGS/vite.log" 2>&1 &
  pids+=($!)
  (cd apps/web && VANGOGH_SERVER_URL=http://127.0.0.1:$PORT exec node node_modules/vite/bin/vite.js preview --port "$PREVIEW_PORT" --strictPort) > "$LOGS/preview.log" 2>&1 &
  pids+=($!)
  wait_workspace "http://localhost:$WEB_PORT" "${pids[1]}" &&
    wait_workspace "http://localhost:$PREVIEW_PORT" "${pids[2]}"
}

# --- Global gates -------------------------------------------------------------------------------
step "fmt" "$LAST" -- cargo fmt --all --check
step "crate-dependencies" "$LAST" -- python3 scripts/check-crates.py
step "clippy" "$LAST" -- cargo clippy --workspace --all-targets -- -D warnings
step "cargo-test" "$CARGO_COUNT" -- env TS_RS_EXPORT_DIR="$WS/generated" cargo test --workspace
step "adapter-pytest" 'grep -E "passed|failed" | tail -n 1' -- bash -c "cd tools/claude-adapter && uv sync --group dev -q && uv run pytest -q"
step "native-agent" "$LAST" -- node --test scripts/native-agent.test.mjs
step "lens-driver" "$LAST" -- node --test tools/vangogh-lens/lens.test.mjs
step "adapter-e2e" "$CARGO_COUNT" -- cargo test -p vangogh-ai --test adapter_e2e -- --ignored
contract_args=(--check)
if [[ -z "$ONLY" ]]; then
  contract_args+=(--skip-tests)
  export TS_RS_EXPORT_DIR="$WS/generated"
fi
step "contracts" "$LAST" -- bash scripts/gen-contracts.sh "${contract_args[@]}"
step "typecheck" "$LAST" -- pnpm typecheck
step "web-test" "$VITEST_COUNT" -- pnpm test:web
step "build-layout" "$LAST" -- pnpm build:layout
step "build-wasm" "$LAST" -- pnpm build:wasm
# After the engines: the production build copies public/{engine,layout} into dist (vite preview, e2e:perf).
step "web-build" 'grep -E "built in" | tail -n 1' -- pnpm --filter @vangogh/web build
step "build-wasm-check" "$LAST" -- bash scripts/build-wasm.sh --check
step "bundle-size" 'grep -E "^(ok|OVER)" | sed -E "s/ +/ /g; s/raw [0-9.]+ KiB //" | paste -sd ";" -' -- bash scripts/bundle-size.sh --check
step "bench" 'grep -E "^(relayout|drag|typing|undo|bulk|load|save|render|memory)" | awk "{print \$1\" p10 \"\$2\" \"\$3}" | paste -sd ";" -' -- bash -c 'cargo run -q -p vangogh-bench --release -- --check && ! grep -q "^known" crates/vangogh-bench/budgets.toml'

# --- Phase 0–4 suites ----------------------------------------------------------------------------
step "layout-conformance" 'grep -E "fixtures match"' -- sh crates/vangogh-layout/tests/conformance/run.sh
step "codegen-fidelity" 'grep -E "fixtures match"' -- sh crates/vangogh-codegen/tests/fidelity/run.sh
# Full workspace runs above already include these suites. Keep targeted gate selectors.
if [[ -n "$ONLY" ]]; then
  step "render-reference" "$CARGO_COUNT" -- cargo test -p vangogh-render --test reference
  step "render-multiscript" "$CARGO_COUNT" -- cargo test -p vangogh-render --test multiscript
  step "undo-props" "$CARGO_COUNT" -- cargo test -p vangogh-commands --test undo_props
  step "random-ops" "$CARGO_COUNT" -- cargo test -p vangogh-doc --test random_ops
  step "ai-scope-fuzz" "$CARGO_COUNT" -- cargo test -p vangogh-ai --test scope_fuzz
  step "server-policy" "$CARGO_COUNT" -- cargo test -p vangogh-server --test policy
  step "command-coverage" "$VITEST_COUNT" -- pnpm --filter @vangogh/web exec vitest run src/commandCoverage.test.ts
fi

# --- Browser: every e2e suite, then the performance budgets (needs the stack) -----------------------
if [[ -z "$ONLY" || "e2e-all e2e-perf" == *"$ONLY"* ]]; then
  if start_stack; then
    step "e2e-all" "$E2E_COUNT" -- env VANGOGH_WEB_URL=http://localhost:$WEB_PORT bash scripts/e2e-all.sh "$LOGS/e2e"
    mkdir -p "$LOGS/perf"
    step "e2e-perf" 'grep -E "cold load|p99|hover outline|memory|GPU:" | sed -E "s/^✓ //; s/ \(budget [^)]*\)//" | paste -sd ";" -' -- env VANGOGH_WEB_URL=http://localhost:$PREVIEW_PORT pnpm --filter @vangogh/web e2e:perf "$LOGS/perf"
  else
    failed=1
    rows+=("| e2e (stack) | ❌ FAIL: the server or Vite didn't start (logs: $LOGS/server.log, vite.log) | - | - |")
  fi
fi

# --- Phase 2: live AI evals (real Claude calls; only with --live) --------------------------------
if [[ $LIVE -eq 1 ]]; then
  if [[ -z "${VANGOGH_ADAPTER_URL:-}" ]]; then
    export VANGOGH_ADAPTER_KEY=gate-$RANDOM$RANDOM VANGOGH_ADAPTER_URL=http://127.0.0.1:$ADAPTER_PORT
    CLAUDE_ADAPTER_API_KEY=$VANGOGH_ADAPTER_KEY uv run --project tools/claude-adapter claude-adapter serve --host 127.0.0.1 --port "$ADAPTER_PORT" > "$LOGS/adapter.log" 2>&1 &
    pids+=($!)
    for _ in $(seq 1 60); do curl -s -o /dev/null "$VANGOGH_ADAPTER_URL/" && break; sleep 1; done
  fi
  cargo build -q -p vangogh-cli
  for i in 1 2 3; do
    step "eval-fix-contrast-$i" eval_summary -- eval_run --only fix-contrast --max-ms 30000
  done
  step "eval-full" eval_summary -- eval_run --min-pass 0.8
fi

# --- Results ---------------------------------------------------------------------------------------
if (( ${#rows[@]} == 0 )); then
  echo "No gate matched --only $ONLY" >&2
  exit 2
fi
mkdir -p "$(dirname "$OUT")"
{
  echo "# Gate results"
  echo
  echo "Written by \`scripts/gate.sh$([[ $LIVE -eq 1 ]] && echo " --live")$([[ -n "$ONLY" ]] && echo " --only $ONLY")\` on $(date -u +%Y-%m-%dT%H:%MZ) at \`$(git rev-parse --short HEAD)\`$DIRTY."
  echo "Machine: $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | sed 's/^ //') · $(nproc) threads · load $(cut -d' ' -f1-3 /proc/loadavg) at the end. Logs: \`$LOGS\`."
  echo
  echo "| Check | Result | Numbers | Time |"
  echo "|---|---|---|---|"
  printf '%s\n' "${rows[@]}"
  echo
  echo "The SVG-renderer e2e run of § 5 is gone with D20 (Skia is the only canvas renderer)."
  [[ $LIVE -eq 1 ]] || echo "Live AI evals not run (\`--live\`)."
} > "$OUT"
echo "results: $OUT"
exit $failed
