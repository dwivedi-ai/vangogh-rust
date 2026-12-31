# 14 — Quality, Performance & Testing

## Performance budgets (enforced in CI on reference hardware profiles)

| Scenario | Budget |
|----------|--------|
| Cold load (WASM cached) → interactive, 10 MB file | ≤ 2.0 s |
| Cold load first visit (WASM download, fast 4G excluded) | ≤ 4.0 s on broadband |
| Pan/zoom on 100k-node page | ≥ 60 fps median, p99 frame ≤ 33 ms |
| Hover / selection change (overlay only) | ≤ 2 ms engine time |
| Drag single node, 10k-node frame, with snapping | ≤ 8 ms per frame |
| Incremental relayout after one property change (10k nested auto layout) | ≤ 4 ms |
| Main component edit propagating to 5k instances | ≤ 16 ms to visible update (progressive OK) |
| Hit test | ≤ 1 ms |
| Typing in a 5k-character text node | ≤ 4 ms per keystroke |
| Memory, 100k-node document | ≤ 1 GB tab total (target 600 MB) |
| WASM bundle (gzip) | Tracked per PR. Alert on > +2% |

Benchmark documents live in `fixtures/bench/` (synthetic generators + real-world-style files).
`criterion` covers Rust micro-benchmarks. A Playwright harness measures in-browser frame timings
via `performance` marks.

## Test strategy

| Layer | Tooling | What |
|-------|---------|------|
| Unit (Rust) | `cargo test`, `insta` snapshots | Ops, validation, geometry, layout, text metrics, codegen |
| Property-based | `proptest` | Random transaction sequences: apply then undo restores state. Invariants hold. Serialization round-trips |
| Multiplayer convergence | `proptest` + simulated network (reorders, drops, delays) | N clients plus server converge to an identical document. No cycles. No lost acked ops |
| Golden images | Headless native render + `image-compare` (per-pixel with tolerance) | Every paint, effect, blend, mask, text case. WASM vs native parity |
| Layout conformance | Headless Chromium (Playwright) vs `vangogh-layout` | Boxes from generated CSS match engine boxes |
| Text conformance | Corpus across scripts | Line breaks, metrics, caret positions vs references |
| Migrations | Fixtures from every schema version | Load → migrate → validate → render golden |
| Fuzzing | `cargo-fuzz` | File parser, SVG import, clipboard HTML, command args |
| TS unit | Vitest | Shell view models, input widgets |
| E2E | Playwright | Real user flows: draw, auto layout, components, export, undo |
| Visual regression (UI) | Playwright screenshots | Shell panels and states |
| Accessibility (editor UI) | axe-core in Playwright | Panels, dialogs, menus |

### The "command coverage" check

A CI test enumerates UI actions (menu items, shortcuts, panel controls) and asserts each
dispatches a registered command. This enforces principle #2 ("one way to change things") and AI
foundation F1.

### Invariants checker

Runs after every transaction in debug and test builds:
- Every node's parent exists, and there are no cycles.
- Fractional indexes are unique per parent.
- Allowed parent/child kinds. Instances have no stored children.
- Variable aliases are acyclic. Bound variable types match property types.
- Style and component references resolve (or are explicitly marked missing).

## Observability

- Client: error reporting (Sentry-compatible) with WASM symbolication (DWARF / source maps),
  plus a performance telemetry sample (frame times, long tasks, memory), opt-in.
- Server: structured logs (`tracing`), metrics (op throughput, actor count, sync latency), and
  traces across gateway → actor → storage.
- In-app debug panel (dev builds): frame timing graph, dirty-region visualization, cache hit
  rates, op log viewer, document inspector (raw node JSON), and replay of a recorded session.

## Developer experience

- `just dev`: watches Rust (rebuilds WASM incrementally) and runs the Vite dev server with HMR
  for the shell.
- `just test`, `just bench`, `just golden-update`, `just fixtures`.
- Recorded-session replay: input event logs can be replayed deterministically, which is very
  useful for bug reports and performance regressions.
- Conventional commits, required CI checks, and a CODEOWNERS split by crate/package.
- Architecture docs (this folder) are updated alongside changes. Decisions go to the decision log
  in [02](02-architecture.md#decision-log).

## Definition of done (any feature)

1. Exposed as a command with schema and description (F1).
2. Undoable and attributed. Passes invariants.
3. Works headless (CLI) where applicable.
4. Golden or conformance tests added for visual or layout behavior.
5. Within performance budgets.
6. Keyboard accessible in the shell. Shortcut registered if applicable.
7. Serialized, migrated, and round-trips through file format and clipboard.
8. Documented in the feature catalog with its status updated.
