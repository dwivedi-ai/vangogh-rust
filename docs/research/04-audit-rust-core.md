# 04 — Audit: Rust document core

*Read-only audit, 2026-11-19, commit `c278e85`. Scope: `vangogh-geometry`, `vangogh-schema`, `vangogh-doc`,
`vangogh-commands`, `vangogh-layout`, `vangogh-io`, `vangogh-tokens`.*

**Verdict:** the core is well engineered and performance-aware — copy-on-write storage, deferred child lists, a
layout cache, instance delta writes — with very little dead code. The lag and misbehaviour come from a few
structural choices, not from junk.

## Top five findings

1. **Every property set goes through JSON and a full validate, including derived layout ops.** Each `Op::Set`
   clones the whole Node, serialises *the one top-level field* the path is in to JSON, sets the path, deserialises
   it back, then runs a full `Node::validate` (`vangogh-doc/src/doc.rs:819-866`, `fields.rs:13-25`) **(verified;
   only the field, not the whole node, round-trips)**. Layout write-back clones the node again and goes through
   `Op::set` (`layout.rs:733-752`, `ops.rs:40-41`), so dragging inside an auto-layout chain costs about two Sets per
   moved sibling per frame. Instance writes already skip this path (`apply_writes`/`copy_props`,
   `doc.rs:540-616`), proving the fix: a typed fast path for `transform`/`size`. Confidence: high on mechanism,
   medium on cost (amplified by debug builds).
2. **Derived geometry and instance propagation are stored inside the user's transaction** (D15/D28,
   `doc.rs:362-470`). The transaction, its undo inverse, the op-log record and the broadcast all grow with
   instances × layers; the server broadcasts the full transaction (`vangogh-server/src/docs.rs:1157`). Undo merging
   prepends the new inverse by copying the whole list (`history.rs:88-93, 125-129`): O(n²) across a drag or picker
   burst, and undo replays every intermediate step. Confidence: high.
3. **Text measurement is a process-wide global set as a side effect** — a `OnceLock` (`vangogh-doc/src/layout.rs:35-40`)
   installed only by `Registry::standard()` (`vangogh-commands/src/lib.rs:164`). The browser preview layout never
   measures text (`vangogh-layout-web/src/lib.rs:6`); measurements change with loaded fonts (server `docs.rs:1086`).
   Two measuring functions exist: `vangogh-render text.rs:1019 measure` (used by commands `create.rs:437`,
   `markup.rs:1373`) and `text.rs:1033 metrics` (used by derive). Derived geometry therefore depends on process and
   font state: previews can jump on commit and replays may not match. This is also the main reason
   `vangogh-commands` depends on `vangogh-render` (Skia).
4. **A panic during apply leaves the live document half-changed.** The server holds the doc in a
   `tokio::sync::Mutex` (no poisoning; `docs.rs:13, 194`) and mutates it in place (`registry.exec(&mut st.doc…)`,
   `docs.rs:886`). vangogh-doc has 51 `expect`s, mostly on the mutation path (`doc.rs:556, 592-598, 831, 850`,
   `instances.rs:772, 833, 916, 1091`). Fix: apply to a copy-on-write clone and swap, or `catch_unwind`.
   Confidence: high on mechanism, low-to-medium on likelihood.
5. **AI drafts: rebase and partial accept.** `Draft::rebase` re-applies each remaining op as its own transaction
   with a full derive pass and silently drops ops that fail (`draft.rs:118-135`); the server ignores the dropped
   count (`vangogh-server/src/ai.rs:1054`) and runs this after every partial accept. A dropped parent create
   cascades to its children with no notice. `pick_ops` only pulls in created parents and children
   (`draft.rs:25-80`); a picked Set that binds a variable/style/component the draft created fails with a link
   error. `Draft::apply` serialises the whole node per Set to record base values (`draft.rs:174-181`). Confidence:
   medium. (This matches the known "stale suggestion" issue in the old HANDOFF.)

## How it works

- **Data structure.** A flat normalized `CowMap<NodeId, Arc<Node>>` (`vangogh-schema/src/cow_map.rs`): chunks of up to
  1,024 entries behind an `Arc`, so a clone copies only chunk pointers. Tree shape lives only in `parent` +
  `FractionalIndex`. `Doc` adds a CoW children index, deferred "stale" child-list edits, a font/image reference
  index and a one-chain layout cache (`doc.rs:93-110`). `Node` is one fat struct with ~49 optional per-kind fields;
  variables, styles and collections are nodes under a `Definitions` node.
- **Command → transaction.** The `Registry` maps 134 string names to handlers taking JSON (`lib.rs:194-275`).
  Planning runs on `&Doc` to produce `Vec<Op>`, then reconcile passes (bindings, variant names, overrides).
  `Doc::apply` applies the four primitive ops (Create/Delete/Set/Move, `ops.rs`), logs inverses, rolls back on
  error, then derives: variables → instances → text/groups/auto layout until nothing changes (`doc.rs:427-505`).
  Derived ops are appended to the same transaction.
- **Undo/redo.** `History` keeps stacks of inverse op lists replayed as new transactions (origin Undo/Redo), with
  merge keys, groups and selection steps (`history.rs`).
- **Drafts.** A CoW clone of the Doc plus input ops, staged ops (input + derived) and base values; accept replays
  only the input ops on the live doc (`draft.rs:85-206`).
- **Instances.** Materialized as real nodes with `instanceSource` paths, kept in step by a derive pass: delta copies
  for edits to mains, full rebuilds otherwise, deterministic ids (`instances.rs:1-24, 486-605`).
- **Layout.** Incremental: only dirty chains; the last chain's tree is cached in `vangogh-layout` (zero
  dependencies; `layout.rs:79-99`); other chains rebuild from scratch.
- **Serialization.** JSON snapshot `format: "vangogh/0"` with a `derived` stamp. `MIGRATIONS = &[]`
  (`vangogh-io/src/lib.rs:41`) **(verified)**, one fixture.

## Performance, ranked

1. JSON round-trip, two Node clones and full validate per Set. High.
2. Derived and instance ops materialized into transactions, undo and broadcast; O(n²) undo merge. High/medium.
3. Browser preview relayout per frame: stringify subtree → wasm parse → `Doc::for_layout` (index + validate every
   node) → layout from scratch → stringify ops (`layout-web/src/lib.rs:20-45, 61-66`). Medium.
4. Draft rebase does one derive pass per op; draft apply serialises whole nodes. Medium.
5. The layout cache holds one chain (`layout.rs:103-112`): alternating edits between two chains rebuild. Low/medium.
6. Selector: `:visible`/`:locked` walk ancestors per node; dotted attributes serialise whole nodes
   (`selector.rs:856, 970, 987`); `:has` walks subtrees per candidate (`:1056`). Used only by AI, CLI, evals. Low.

## Correctness risks

| Crate | unwrap | expect | panic!/unreachable! |
|---|---:|---:|---:|
| geometry | 0 | 2 | 0 |
| schema | 3 | 10 | 1 |
| doc | 1 | 51 | 3 |
| commands | 156 | 64 | 4 |
| layout | 0 | 13 | 1 |
| io | 0 | 3 | 0 |
| tokens | 0 | 17 | 5 |

- Commands' hotspots (`markup.rs` 25, `arrange.rs` 25, `variants.rs` 23) run after validation during planning:
  lower risk (they fail the request). Most dangerous: `doc.rs:831` panics if the `fields!` table and
  `is_settable_path` drift (guarded by a test, `fields.rs:107`).
- Schema versioning: the format tag has never been bumped; zero migrations. `Node` has no
  `deny_unknown_fields` (a renamed field is silently dropped on load) while `TextStyle` (`text.rs:282`) and
  `VariableAlias` (`variables.rs:97`) deny unknown fields (the same kind of change fails the whole load). Normalize
  errors on load are ignored (`io lib.rs:79`).
- Undo exactness relies on deterministic derive, which the global measurer (finding 3) breaks.

## Junk

- Pub fns with zero references: `schema variables.rs:133 literal_type`, `text.rs:167 with_value`. Test-only:
  `effect.rs:70 drop_shadow`, `paint.rs:277 tone_table`, four doc test helpers. `#[allow(dead_code)]` only in test
  support.
- Unused/speculative: `Origin::Migration`, `Origin::Remote` never constructed; `Actor::Plugin` only in tests; a
  migration framework with no migrations; `vangogh-layout/src/css.rs` (395 LOC) used only by conformance tests and
  the capture spike, while codegen ships its own flex→CSS mapping (`codegen/src/emit/web.rs:758-783`) — the
  conformance suite checks code that doesn't ship.
- Duplication: the markup format spans three crates (parser `commands/markup.rs` 2,159 + `layout_markup`/
  `text_markup`; writer `vangogh-ai/src/outline.rs` 465; `schema paints_css`/`grids_css`); `markup.apply` builds
  nodes directly rather than reusing create handlers; text is measured twice at creation; the TS `DocMirror`
  re-implements op application without validation (`packages/engine/src/doc.ts:383-430`).
- Tests are not bloated (~37.3k source vs ~20.5k test LOC). `undo_props.rs` (every command undoes and redoes
  exactly) is high value; `commands/src/tests.rs` is a 2,097-line single file.

## Public API surface

- `vangogh-doc`: `Doc`, `Op`, `Transaction`, `Actor`, `Origin`, `Applied`, `ChangeSummary`, `Draft`/`Pick`/`pick_ops`,
  `History`, `IdGen`, `Selector`/`Query`, `Ref`, `diff_ops`, instance helpers, pub modules
  `layout`/`path`/`definitions`/`token_set`.
- `vangogh-commands`: `Registry`, `CommandCtx`, `CommandOutput`, `CommandError`, `CommandInfo`; pub modules
  `ds_names`, `layout_markup`, `library`, `library_swap`, `text_markup`, `token_export`, `tokens`.
- 134 commands: node.* (~45), variable.* (21), component/instance/variant.* (19), style.* (7), text.* (7),
  library.* (6), page.* (5), shape.* (7), plus autoLayout, screen, boolean, line, markup. Overlaps:
  `node.setFill` ⊂ `node.setPaints` ⊂ `node.setProperties`; `node.move`/`translate`/`setPosition`/`setGeometry`/
  `resize`; `node.applyStyle` vs `style.apply`; `autoLayout.set` vs `node.setLayout`.
- TS mirroring: ~98 schema ts-rs exports, 14 from doc/commands; 257 generated files. Command *arguments* derive only
  `JsonSchema`, not ts-rs: the web calls `exec(command: string, args: Record<string, unknown>)`
  (`actions.ts:232`) and Set values are `unknown`.

## Layering

- `doc → layout`: justified (only `vangogh-doc/src/layout.rs`, the derive pass).
- `doc → tokens`: not justified — used only by `token_set.rs` (448 LOC, an export adapter). Move it next to
  `commands/token_export.rs`.
- `commands → render`: a layering violation — four uses: `text.rs:68`, `lib.rs:164` (measurer), `vector.rs:276`
  (boolean outline), `vector.rs:520` (stroke outline). It pulls Skia into ai, codegen, lint, mcp, cli and server.

Proposed layers: **L0** geometry, layout (pure) · **L1** schema (move CSS-string and shape-path helpers out) ·
**L2** vangogh-doc core with an injected `GeometryServices` trait (text metrics, path booleans) instead of the
global `OnceLock`; selector + query split into `vangogh-query` · **L3** commands depending only on doc + services;
`vangogh-render` implements the services · **L3b** a `vangogh-markup` crate holding parser and outline writer ·
**io** must own real migrations. Minimal stable core: geometry + layout + schema + doc + commands (~25k LOC).

First refactors, safe because `undo_props` and the conformance tests cover them: typed Set fast path; apply to a
clone then swap; inject the text measurer; batch rebase in drafts; coalescing undo merge.
