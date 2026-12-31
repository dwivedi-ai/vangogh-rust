# 07 — Engineering practices to adopt

*What large, long-lived codebases do to stay clean and fast, and the rule vanGogh takes from each. Compiled
2026-11-19.*

## Why this matters here

vanGogh grew to ~250k lines in six weeks through parallel AI-agent lanes. Nothing enforced layering, the gates
measured engine micro-operations instead of what users feel, and decisions were frozen in a handoff log
("do not re-litigate") without measurements that could reopen them. Large projects solve exactly these problems
with tooling, not willpower.

## Practices and the rule we take

| Source | Practice | Rule for vanGogh |
|---|---|---|
| **Chromium — DEPS / checkdeps** | Every directory declares `include_rules`; `components/` may depend only on the public Content API and never on `chrome/`; lower layers call upward only through delegate interfaces. A presubmit check fails the change otherwise. | Crate and folder layering is **checked in CI**: an allowlist of crate edges (from `cargo metadata`) and TS import rules. A violation fails the build. |
| **Chromium — threading rules** | Blocking calls on the UI or IO threads are asserted in debug builds (`ScopedBlockingCall`, thread restrictions); work is posted to task runners. | No I/O under the document lock and no blocking work on async threads. Enforce with clippy `await_holding_lock`, a ban on `std::fs` in async server modules, and a lock type that can't be held across `.await`. |
| **Chromium — tracing and perf bots** | `TRACE_EVENT` → Perfetto; benchmarks of real user stories on perf bots; automated bisection of regressions; size bots with budgets. | Trace the edit path (lock wait, apply, derive, fsync, broadcast; frame time in the browser). Benchmark **journeys** (drag in auto layout, nudge burst, typing, AI streaming while editing), not just engine calls. Keep the bundle-size budget. |
| **Chromium — flag expiry** | Every flag has an owner and an expiry milestone; expired flags are removed by process. | Optional features sit behind cargo/env flags that each have an owner and an end date — then they ship or get deleted. |
| **Google — Code Yellow** | A declared period where a team stops feature work to fix a fundamental problem. | Declare one now: no new features until the lag and reliability phases pass their benchmarks. |
| **Rust / bors — "not rocket science"** | The repository always passes its tests: a merge queue tests the merge result before it lands. | `main` is always green; changes land through a merge queue or required checks on PRs. |
| **VS Code — layered source** | `base → platform → editor → workbench`, enforced by lint so lower layers never import higher ones. | The same for the TypeScript packages and editor folders. |
| **Figma — multiplayer** | Clients apply their own edits immediately; the server is the authority with per-property last-writer-wins; one engine document per client. | One client document (the wasm engine's), optimistic local apply, server authority — already the plan in D5/D8/D42, never finished. |
| **rust-analyzer — ARCHITECTURE.md** | A short, current, in-repo map of the codebase: entry points, layers, invariants. | Keep an as-built `ARCHITECTURE.md` and decision records in the repo, not in a private checkout. |
| **Feathers — characterisation tests** | Pin current behaviour before changing legacy code. | Before each refactor, add tests for the behaviour it touches (stale-suggestion accept, crash recovery, accept/cancel after errors). `undo_props`, layout conformance, render and codegen goldens already exist — reuse them. |
| **Fowler — strangler fig, branch by abstraction, parallel change** | Replace a system piece by piece behind an interface; expand → migrate → contract. | No big-bang rewrites. Every API or format change: add the new path, migrate callers, delete the old. |
| **Small changes, revert first** | Chromium/Google land small CLs; a regression is reverted first and investigated after. | One concern per PR; refactors and behaviour changes never share a PR; performance PRs carry before/after numbers. |

## Presubmit checks to add (run locally and in CI)

- Layering allowlist (Rust crates, TS imports).
- Banned patterns: `std::fs` in async server code; clippy `await_holding_lock`; clippy `unwrap_used` denied in
  non-test server and doc code.
- No references to documents that don't exist in the repo.
- Soft cap on file size (warn above ~800 lines).
- No test hooks in the production bundle (`window.__vangoghTest` absent from `dist`).
- Journey performance budgets and the existing bundle-size budget.

## Rules for AI-agent work

- One lane per layer; a change that crosses a layer needs a decision record first and human review.
- Every agent PR passes presubmit.
- Fewer parallel lanes on core crates.
- Measurements, not handoff notes, are what reopen a decision.

## Sources

- [Chromium checkdeps](https://chromium.googlesource.com/chromium/src/+/main/buildtools/checkdeps)
- [Chromium flag expiry](https://chromium.googlesource.com/chromium/src/+/main/docs/flag_expiry.md)
- [How Figma's multiplayer technology works](https://madebyevan.com/figma/how-figmas-multiplayer-technology-works/)
- [Not Rocket Science (bors / Google TAP)](https://graphite.com/blog/bors-google-tap-merge-queue)
- [VS Code core architectural layers](https://deepwiki.com/microsoft/vscode/1.2-core-architectural-layers)
