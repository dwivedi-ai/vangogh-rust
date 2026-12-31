# vangogh-bench

The performance budgets of [docs/14](../../docs/old-docs/14-quality-performance-testing.md) as runnable
scenarios. Each scenario builds a seeded fixture in code and times one user action through the
public APIs the server uses: the command registry (`Registry::exec` → `Doc::apply`, including the
auto layout pass), `History` undo, `vangogh-io`, and `vangogh-render`. No framework: a warm-up, N timed
rounds, then p10 (the gate), the median and p95.

```sh
cargo run -p vangogh-bench --release                       # run all scenarios, print the table
cargo run -p vangogh-bench --release -- --check            # exit 1 if a p10 is over budget
cargo run -p vangogh-bench --release -- --json out.json    # also write a JSON report (with the machine)
cargo run -p vangogh-bench --release -- --only relayout --only drag
cargo test -p vangogh-bench                                # smoke: every scenario on a tiny fixture
```

A full run takes about 1–2 minutes (the two 100k bulk-delete scenarios take most of it).

## Budgets and KNOWN

[`budgets.toml`](budgets.toml) has one entry per scenario: `unit`, `budget` (the p10 must stay
at or below it; see below), the `docs14` line it enforces (or how it's derived from docs/14 when docs/14
has no line for it), and a `description`.

An entry may name an open issue: `known = "H1.R16"`. A known entry that is over budget prints
**KNOWN** instead of **OVER**, and `--check` doesn't fail on it. So the suite can run in CI now,
before every fix has landed. When a known entry comes in under budget, the table says
`ok (drop known H1.R16)`. Delete the `known` line then, and the budget becomes strict.

The budgets are for the reference machine. The JSON report records the CPU, the number of threads,
and the load average. Numbers aren't normalized across machines.

**Why the gate is p10, not the median.** CI runners and our parallel sessions share machines, and
other work only ever *adds* time to a round. On 2026-10-08, with a load average of 7–12 on the
8-thread reference machine, the median of `undo-redo-1k` measured 17.7 ms against its 16 ms budget,
and alternating A/B runs of the commits before and after the suspected change both measured about
18 ms: machine noise, yet a median gate failed. The fastest tenth of the
rounds (the fastest round when there are fewer than ten) is what the code costs; interference
can't inflate it, while a real regression slows every round, the fastest ones too. The table
still reports the median and p95. When the load average is above half the threads, the binary
prints "machine busy — timings unreliable", and a scenario over budget runs once more (the better
run counts) before `--check` fails.

## Scenarios

| Name | What it times | Fixture |
|---|---|---|
| `relayout` | `node.resize` of one leaf, plus the relayout of its row, section and root | 10 sections × 10 rows × 100 leaves of hugging auto layout (10,113 nodes) |
| `variables` | `variable.setValue` of one semantic colour in its Light mode, plus re-resolving its users and storing the values that changed | a themed file: Primitives (64) ← Theme {Light, Dark} (48 aliases), 10k rectangles in 100 screens alternating Light/Dark, each fill bound to a semantic colour (≈209 users per colour, ≈110 values change per edit) |
| `drag` | `node.translate` of one layer (one drag frame; snapping is TS-side) | a frame of 10k layers |
| `typing` | `text.setContent` adding or removing one character, including Skia re-measurement | a 5k-character auto-height text |
| `undo-redo-1k` | one `History` undo or redo of moving 1k layers (1k ops) | the 10k-layer frame |
| `bulk-delete` | `node.delete` of all 100k layers on a page | 100k rectangles on a page |
| `bulk-delete-undo` | the undo of that delete (100k creates in one transaction) | same |
| `load` | `vangogh_io::load`: read, parse, migrate, validate, index | a realistic ~10 MB design (screens, auto-layout headers and cards, text) |
| `save` | `vangogh_io::save`: serialize, write, fsync, rename | same |
| `render-frame` | `draw_page_culled` of a 1440×900 viewport at 100% into a CPU raster surface: culling against the kept `PageBounds` plus drawing about 570 visible layers | 100k rectangles on a page |
| `memory` | heap retained by `vangogh_io::parse_document` of a 100k-node design (a counting global allocator, installed only in the binary and the smoke test) | the realistic design at 100k nodes |

Command arguments are built as JSON outside the timed region, like a client request. Parsing them
is timed, like it is on the server.

**Not here:**
- **Hit testing:** it lives in TypeScript (`apps/web/src/editor/doc/selection.ts`; H1.W3). Its
  benchmark belongs in vitest.
- **Snapping during a drag:** same; it also belongs in vitest.
- **Main component → 5k instances:** components don't exist yet (Phase 5).
- **Cold load in the browser, WASM bundle size:** these need the Playwright harness (docs/14).

## Results (reference machine)

Measured 2026-10-08 on an 11th Gen Intel Core i7-1165G7 @ 2.80GHz (8 threads), Linux, release
build, after the H1 Tier 2 fixes (R16–R18) and `Document.derived` (session 9). Load average 2.4
(1 min) to 6.8 (15 min) while it ran: other sessions were working.

```
scenario              p10   median      p95   budget  status        fixture
relayout          0.78 ms  0.80 ms  0.88 ms  4.00 ms  ok            10,113 nodes; 51 ops per edit
drag              0.01 ms  0.01 ms  0.01 ms  8.00 ms  ok            10,000 layers in the frame
typing            0.25 ms  0.30 ms  0.32 ms  4.00 ms  ok            5,000 characters
undo-redo-1k      6.51 ms  6.87 ms  7.81 ms  16.0 ms  ok            1,000 ops per step
bulk-delete        110 ms   114 ms   117 ms   100 ms  KNOWN H1.R17  100,000 layers
bulk-delete-undo   107 ms   123 ms   180 ms   100 ms  KNOWN H1.R17  100,000 layers
load              98.9 ms   102 ms   115 ms  1000 ms  ok            10.0 MB, 10,805 nodes
save              28.5 ms  29.5 ms  30.2 ms   500 ms  ok            10.0 MB, 10,805 nodes
render-frame      1.29 ms  1.95 ms  3.62 ms  16.7 ms  ok            100,000 layers, 570 in view
memory            195 MiB  195 MiB  195 MiB  200 MiB  ok            100,037 nodes; 6,182,195 allocations to load
```

Before them: relayout 6.5 ms, bulk delete 2.9 s and its undo 1.3 s (quadratic), render frame
18–50 ms.

- **`relayout`:** the document keeps the layout tree of the chain it edited last; an edit
  updates the changed layers in it and re-lays out only what depends on them.
- **`bulk-delete` and `bulk-delete-undo` (H1.R17, still KNOWN):** child lists are edited once per
  parent per transaction, so both are linear, at the budget's edge under load. What's left is
  the per-node cost of `Document::nodes` (a `BTreeMap` of ~900-byte `Node`s: insert, remove,
  clone and validate per layer). Boxing `Node`'s large optional fields would cut it, and memory.
- **`load`** includes bringing derived geometry up to date (`Doc::normalize`) unless the file is
  stamped current (`Document.derived`, as every file vanGogh saves is): 392 → ~100 ms.
- **`memory`** passes, but only just: about 2 KB and 60 allocations per node.

## Adding a scenario

1. Write a `fn(&Run) -> Outcome` in [`src/scenarios.rs`](src/scenarios.rs) and add it to `ALL`.
   - Build its fixture with [`src/fixtures.rs`](src/fixtures.rs): seeded, generated in code, sized
     with `run.size(full)`, so the smoke test runs it tiny.
   - Time it with `run.time(warmup, iters, setup, routine)`. Only the routine is timed; each round
     gets a fresh `setup()` value.
   - Go through the public APIs, the way the server does.
2. Add its entry to `budgets.toml`. `cargo test -p vangogh-bench` checks that the budgets name exactly
   the scenarios that exist, with matching units.
