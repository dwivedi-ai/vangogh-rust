# Plan — Phase 5 (Design system) and Phase 6 (Cloud & multiplayer)

Written 2026-10-15 for orchestrator session 4 (user GO, HANDOFF § User decisions, 2026-10-15). Scope = TODO § Phase 5
and § Phase 6, docs/13 exits, docs/08, docs/10, DIRECTION §6–7. Read with CLAUDE.md, ORCHESTRATION.md, TODO § S4.

**Ground truth this plan is built on (checked in code, 2026-10-15):**
- `Document` is a flat map of `Node`s; nothing for components, variables or styles exists yet (`NodeKind` has 15
  kinds, none of them design-system; `node.rs`). `Doc::pages()` = `children(ROOT_ID)` (~100 `ROOT_ID`/`pages()` uses).
- Four ops (`Create/Delete/Set{path}/Move`); derived geometry is **stored** and appended to the same transaction
  (D15 auto layout). `refs.rs` indexes fonts and images and says components/variables/styles join as `Ref` kinds.
- The browser sends **commands** (`Exec {clientSeq, command, args}`), the server executes and its ack drives the canvas
  (D8 deviation: no optimistic apply). `vangogh-wasm` links `vangogh-doc`, not `vangogh-commands`.
- `vangogh-server` persistence is plain files (`workspace.rs`, snapshot + fsync'd op log in `docs.rs`, `comments.rs`,
  `blobs.rs`); no storage trait, no SQL.
- `vangogh-ai` already has `Provider::anthropic` (Anthropic API) beside claude-adapter.
- `vangogh-tokens` (DTCG/CSS/Tailwind/Swift/Compose, resolver) is used by nothing; `vangogh-lint` and `vangogh-codegen` have
  `Provider` seams with `binding/tokens/semantics` hooks returning nothing today. `vangogh-layout` has no RTL.
- On this machine: **PostgreSQL 18.6 native** (`initdb`, `pg_ctl`, `postgres`, `psql`), podman 5.8, docker CLI (daemon
  not confirmed). No MinIO.

---

## 0. How workers split the work

**File-ownership groups.** At most one worker per group at a time; a package that touches two groups holds both.
Lane B packages each own one standalone crate (or doc/fixture dir) and run in parallel with everything.

| Group | Files | Note |
|---|---|---|
| **G-core** | `vangogh-schema`, `vangogh-doc`, `vangogh-commands`, `packages/engine/src/generated/` | the only group that runs `pnpm gen:contracts`; others rebase onto it |
| **G-srv** | `vangogh-server`, `vangogh-ai` (+ `skills/`, `evals/`), `vangogh-cli`, `vangogh-mcp`, `docs/api/local-server-api.md` | |
| **G-web** | `apps/web`, `packages/ui`, `packages/engine/src/*.ts` (not `generated/`) | |
| **G-eng** | `vangogh-render`, `vangogh-wasm`, `vangogh-layout-web` | rarely needed |
| **Lane B** | one standalone crate each (`vangogh-tokens`, `vangogh-lint`, `vangogh-codegen`, `vangogh-layout`, new crates), `fixtures/ds/`, `docs/research/` | additive API only; trait methods get defaults |

Workers run in `~/.cache/vangogh-wt/<pkg>` worktrees (branch `s4/<pkg>`, own `CARGO_TARGET_DIR`); the orchestrator verifies
(unit + clippy + typecheck; targeted e2e when UI) and merges. **Full e2e + `scripts/gate.sh` only at each phase exit**
(user, 2026-10-15). Every package: commands registered (AI tools come from the registry), undoable, attributed, tests,
Figma-parity rows ticked, TODO/HANDOFF lines updated.

**Figma parity sources.** Phase 5 UI is specced by package 5.R (new `docs/research/figma-design-system-parity.md`);
existing rows: `figma-panels-parity.md` §2 (UI3 order: component/instance properties first; Appearance has variable
modes; P20 Design tab with nothing selected = page, styles, variables, export), §4 (⌥⌘K / ⌥⌘B, ⌥1/⌥2/⌥3), P43
(purple component rows), §8 (library updates go to file notifications, not toasts).

---

## 1. Phase 5 — architecture decisions

Each has a recommendation. **[USER]** = needs the user; the rest the orchestrator records in docs/02's decision log
(D27…) in package 5.D and proceeds.

| # | Decision | Recommendation |
|---|---|---|
| D27 | Where variables, collections and styles live | **As nodes** of new non-scene kinds (`VariableCollection`, `Variable`, `Style`) under one hidden root child of kind `Definitions` (filtered out of `pages()`). They get ops, undo, drafts, sync, op log, attribution, history and multiplayer LWW per property for free; Figma-REST JSON (`/variables/local`, `/styles`) is a view over them. Alternative (a separate store with its own op kinds, docs/03's plan) duplicates every pipeline. Cost: audit the ~100 `ROOT_ID`/`pages()` uses (5.1) |
| D28 | How instances exist | **Materialized** (D15's pattern): an instance stores its sublayers as real nodes, each with `instanceSource: [sourceIds…]` (the Figma override path); `Doc::apply` propagates main-component edits into instances (minus overridden properties) **in the same transaction**. Render, hit-test, layout, lint, codegen, outline, DocMirror, layers panel keep working unchanged. Child ids are minted by the propagating session; overrides are keyed by source path, never by child id, so they are stable across re-materialization. Alternative (virtual expansion in a derived scene, docs/03) touches every consumer and the web mirror |
| D29 | Variable bindings and modes | `boundVariables: {propPath → VariableId}` + `explicitModes: {collection → mode}` on nodes; resolved values are **stored** on the bound properties by a derive pass in `Doc::apply` (order: variables → styles → instances → layout). A raw edit to a bound property unbinds it (Figma). Resolution = docs/08 (nearest explicit mode, aliases in the target's own collection) |
| D30 | Schema shape | **Figma-REST round-trippable** (DIRECTION §7.1): `componentPropertyDefinitions`/`componentProperties` (BOOLEAN/TEXT/INSTANCE_SWAP/VARIANT + vanGogh `SLOT`), `boundVariables`, `styles`, variable `resolvedType`/`valuesByMode`/`scopes`/`codeSyntax`/`hiddenFromPublishing`; composite tokens with modes (typography, shadow) via styles bound to variables; multi-brand = several collections (Brand × Theme) in core. Plus **semantics** (`role, label, description, alt, intent, codeLink`) and **`layoutDirection` (ltr/rtl/inherit)** on scene nodes (DIRECTION §6.5 Stage 1) |
| D31 | Libraries (local, Phase 5) | Publishing snapshots a file's definitions + components with stable `key`s and a version into `<project>/.vangogh/libraries/<fileId>/<version>.json`; the workspace index lists them across projects. A consumer **copies** used items into its own `Definitions` subtree tagged `library {fileKey, key, version}` (Figma keeps remote components in the file), so every project stays self-contained and offline. "Updates available" = per-item diff of cached vs published; accepting is one undoable transaction. Phase 6 only swaps the publish/subscribe store |
| D32 | Verify before show (DIRECTION §5 edge 3) | Every AI draft gets a **verification record** computed on the staged draft before the person sees it: lint delta (new findings), contrast failures, unbound colours introduced, non-library layers share, detached instances. Shown on the review card as honest numbers; each finding has its fixing command. No silent auto-fix (Decision Kit) |
| D33 **[USER]** | "Restore this screen" semantics (DIRECTION §7.4 #8) | Default: restores the screen's own layers from the version but **keeps today's component definitions**; preview first; an explicit opt-in row "Also restore Button (used on 12 other screens)" per changed component. One undoable transaction |
| D34 **[USER]** | Reference design system for the P5 exit | ≈30 components, collections Brand {vanGogh, Site} × Theme {light, dark}; **Brand "Site" imported from the user's `ankit-site` Tailwind v4 `@theme`** (read-only) so the exit doubles as the user's own system. Alternative: two invented brands |
| D35 **[USER]** | File container (DIRECTION §7.4 #4) | Keep **JSON canonical** (`vangogh/0`), zstd in object storage in Phase 6; no binary container before v1 |

---

## 2. Phase 5 — work packages (in order)

Format: **id · group/lane · size** — goal. *Files.* *Deps.* *Tests/acceptance.* *Parity.*

### Wave 0 — starts now, all parallel (no shared files)

**5.R · lane B (doc) · 3 h** — Figma design-system parity spec, sourced like `figma-panels-parity.md`: create/detach
component, instance panel (UI3 order), variant dropdowns, property controls and the "apply property" icon, swap popover
(search, preview, preferred values), Reset all / per-property reset, Go to main, override and **swap-preservation**
rules, combine as variants, variant grid, component-set purple dashed border, Local variables modal (collections,
modes as columns, groups, alias picker, scopes, code syntax, hide from publishing), binding chips in fields, Appearance ▸
mode picker, styles (four-dot icon, create/edit/detach), Assets panel (⌥2), Libraries modal (⌥3, enable, updates,
per-item review), plus the Figma REST shapes for all of it. Output `docs/research/figma-design-system-parity.md` with a
"vanGogh should" checklist per area and an UNCONFIRMED list for the user's hand checks. *Deps:* none. Feeds 5.W*.

**5.B1 · lane B `vangogh-tokens` · 3 h** — Imports vanGogh needs for real projects: **CSS custom properties + Tailwind v4
`@theme` import** (the user's site) and **Figma REST variables JSON** (`/variables/local` shape) import/export ↔
`TokenSet`. *Files:* `crates/vangogh-tokens/src/{css_import.rs,tailwind_import.rs,figma_rest.rs}`, goldens. *Tests:*
goldens (ankit-site `@theme` copied as a fixture, not modified), round-trip property tests (TokenSet → CSS → TokenSet;
Figma JSON ↔ TokenSet), model-readable errors.

**5.B2 · lane B `vangogh-layout` · 3 h** — RTL: `direction: rtl` for flex (row flow mirrored, `start`/`end` alignment)
and grid; additive `Style.direction`. *Files:* `crates/vangogh-layout/src/{style.rs,flex.rs,grid.rs}`,
`tests/conformance/` cases. *Tests:* Chrome conformance (RTL cases, ≤ 0.5 px), relayout bench unchanged (≤ 4 ms).

**5.B3 · lane B (data) · 3 h** — Reference DS content: `fixtures/ds/tokens/*.tokens.json` (DTCG; primitives,
semantic colours, type, spacing, radius, shadow; Brand × Theme modes) and `fixtures/ds/SPEC.md` (the ≈30 components
with variants, properties, slots, descriptions, which tokens each binds; the 20 screens of the app with their
component use). Validated by `vangogh-tokens` in a test. *Deps:* D34 (Brand "Site" from 5.B1's Tailwind import).

**5.D · orchestrator · 1 h** — Record D27–D35 (docs/02), update docs/03 (Definitions, materialized instances),
docs/08 (resolution order, D31), docs/api skeleton for the DS endpoints; ask the user D33–D35.

### Wave 1 — core model (G-core, strictly sequential)

**5.1 · G-core · 4 h** — Schema. New kinds `Definitions`, `VariableCollection`, `Variable`, `Style`, `Component`,
`ComponentSet`, `Instance`; Node fields `component`, `componentSet`, `instance`, `instanceSource`, `boundVariables`,
`styles` (fill/stroke/text/effect/grid), `explicitModes`, `semantics`, `layoutDirection`; data blocks
`VariableData`/`CollectionData`/`StyleData` (D30). `accepts_child` rules (instances accept only materialized children;
component sets only components; Definitions only definition kinds). `pages()` filters to `Page`; audit every
`ROOT_ID`/`pages()` use (Rust + TS). Invariants: alias acyclic, bound type matches property type, refs resolve or are
marked missing, instance children carry `instanceSource`. `Ref::{Component,Variable,Style}` in `refs.rs`.
*Files:* `vangogh-schema/src/{node.rs,component.rs*,variables.rs*,styles.rs*,semantics.rs*,lib.rs}`,
`vangogh-doc/src/{doc.rs,refs.rs,query.rs}`, `vangogh-io` load validation, `pnpm gen:contracts`. *Tests:* serde round trip
proptest, invariant unit tests, schema/TS contract test, every existing test green (no behaviour change).

**5.2 · G-core · 5 h** — Variables. Derive pass `vangogh-doc/src/resolve.rs` (D29); commands `variable.createCollection`,
`variable.renameCollection`, `variable.addMode`/`renameMode`/`removeMode`/`setDefaultMode`, `variable.create`,
`variable.rename`, `variable.setValue {mode, literal|alias}`, `variable.setScopes`, `variable.setCodeSyntax`,
`variable.setHidden`, `variable.delete` (bound users keep their last value, unbound), `variable.bind`/`unbind`
(validates scope + type), `node.setMode`; raw edits on bound paths unbind (in `edit.rs` helpers). *Files:*
`vangogh-doc/src/{resolve.rs*,doc.rs}`, `vangogh-commands/src/variables.rs*`, `helpers.rs`, `lib.rs`. *Tests:* **oracle
property test** — random collections/modes/alias graphs resolved by `resolve.rs` must equal `vangogh_tokens::Resolver`
(dev-dependency); cycles rejected at write; mode change on a frame touches only its subtree; undo/redo property test
extended to the new commands; bench: re-resolve after one variable change on a 10k-binding file ≤ 4 ms
(`vangogh-bench` scenario `variables`). *Parity:* 5.R § Variables.

**5.3 · G-core · 3 h** — Styles. `style.create` (from a node's paint/text/effect/grid), `style.update`, `style.apply`,
`style.detach`, `style.rename`/`reorder`/`delete`; styles may bind variables (text size → `type/body/size`); derive
pass propagates style edits to users. *Files:* `vangogh-commands/src/styles.rs*`, `vangogh-doc/src/resolve.rs`. *Tests:*
propagation, detach on local edit, undo props.

**5.4 · G-core · 6 h** — Components and instances. `component.create` (⌥⌘K: selection → component; several →
`component.createMultiple`), `instance.create {component, parent, x, y}`, materialization + propagation pass
`vangogh-doc/src/instances.rs` (D28), override recording (any `Set` on an instance child records the property in the
instance's `overrides[sourcePath]`; position/size of children not overridable except text resize and visibility,
docs/08 rule 4), nested instances, cycle rejection, deleting a main leaves instances working with a "missing main"
marker and `component.restore`. *Files:* `vangogh-doc/src/{instances.rs*,doc.rs}`, `vangogh-commands/src/components.rs*`.
*Tests:* property test "every instance child = source ⊕ overrides" after random main edits/overrides/undo; nested
3-deep; **bench `components`: main edit → 5k instances ≤ 16 ms** (docs/14) in `vangogh-bench`.

**5.5 · G-core · 3 h** — Overrides lifecycle: `instance.resetOverrides {paths?}` (all / per property), `instance.detach`
(⌥⌘B; nested instances stay instances), orphaned overrides kept hidden and purged on reset, `component.goToMain`
(query). *Tests:* docs/08 rules 1–5 as unit tests, undo props.

**5.6 · G-core · 5 h** — Variants and component properties. `componentSet.combineAsVariants`, `variant.add`
(auto-incremented value), `component.addProperty`/`editProperty`/`removeProperty` (BOOLEAN→`visible`, TEXT→
`characters`, INSTANCE_SWAP→nested `componentId` with preferred values, VARIANT, SLOT), `component.bindProperty
{layer, prop}`, `instance.setProperties {name→value}` (variant switch included), **exposed nested instances**.
*Tests:* Figma REST fixture shapes (`componentPropertyDefinitions` keys `Label#12:3`) round trip; property tests.

**5.7 · G-core · 4 h** — Swap with override preservation (docs/08 rule 3: match by name + hierarchy path), variant
switch keeps custom text, slots (free children area inside an instance, kept across swaps). *Tests:* swap goldens
(button primary → secondary keeps label + icon override; card swap keeps slot content); property test: swap A→B→A
restores overrides that exist in A.

**5.8 · G-core · 3 h** — DS queries + selectors + clipboard. Selector attributes `Instance[component="Button"]`,
`[variant.size="lg"]`, `[bound="color/bg/*"]`, `[style="Body"]`, `:detached`; reverse-index queries "where used";
copy/paste of instances and bound layers within a file (keep refs) and across files (copy the needed definitions into
the target's Definitions, D31 rules, id remap). *Files:* `vangogh-doc/src/{selector.rs,query.rs}`, clipboard commands.
*Tests:* selector unit tests, cross-file paste test, bench selector over 100k layers unchanged (~20 ms).

**5.9 · G-core + G-srv · 5 h** — Local libraries (D31). Commands `library.enable`/`disable`, `library.update {items}`
(one transaction), definitions tagged with `library`; server: `POST /api/files/:id/library/publish` (snapshot +
version), `GET /api/libraries` (workspace-wide), `GET /api/files/:id/library/updates` (per-item diff). *Files:*
`vangogh-commands/src/library.rs*`, `vangogh-server/src/libraries.rs*`, `workspace.rs`, docs/api. *Tests:* publish →
consume in another project → edit → updates diff → accept → undo; offline consumer still renders.

### Wave 1′ — in parallel with Wave 1 (different groups)

**5.B4 · lane B `vangogh-lint` · 3 h** (after 5.2 lands) — `DocProvider` reads real bindings, tokens, semantics;
flip `PLANNED_COMMANDS` (`variable.bind`, `semantics.set`) to available; new rules: unbound spacing/radius when
variables exist, detached instance, local component duplicating a library one, missing alt on images, RTL issues
(physical alignments in `rtl` containers). *Tests:* rule fixtures, property test, 10k layers still ≤ 16 ms.

**5.B5 · lane B `vangogh-codegen` · 4 h** (after 5.2/5.6) — P5.7.2 codegen half: `Provider::token` via `TokenSet`
(name = variable name, fallback = resolved for the node's modes), platform names from `css_name/swift_name/
kotlin_name` (delete `names.rs` duplication), SwiftUI `Color.<swift_name>`; instances emit
`<Button variant="primary" label="Save"/>` (React) with props from component properties; semantics → ARIA/alt.
*Tests:* goldens updated, Chrome fidelity 8/8 kept, TSX typecheck.

**5.10 · G-srv · 4 h** (after 5.2) — Server DS surface + P5.7.2 integration: Figma-REST-shaped reads
`GET /api/files/:id/variables/local`, `/components`, `/component-sets`, `/styles`; tokens bridge `tokens.rs*`
(variables ↔ `TokenSet`; import = `variable.*` commands in **one transaction**, fresh ids, aliases remapped);
`POST …/tokens/import` (DTCG, file-per-mode, CSS/Tailwind v4 from 5.B1, Figma JSON), `GET …/tokens/export?format=
dtcg|css|tailwind4|tailwind3|swift|compose`; errors via `join_errors`; `vangogh tokens import|export` CLI. *Tests:*
import→export golden equality on `fixtures/ds/tokens`, API tests, undo of an import = one step.

**5.W1 · G-web · 6 h** (after 5.2 + 5.10) — Variables UI: Local variables modal (Figma: collections list, modes as
columns, groups, alias picker, scopes, code syntax, hide from publishing, Import/Export menu with downloads), binding
chips in Number/Color inputs + "Apply variable" picker filtered by scope, Appearance ▸ mode picker per collection,
Design tab with nothing selected shows local variables/styles (P20). *Tests:* vitest view models; targeted
`e2e:variables*` (new): create collection + 2 modes, bind fill, switch frame mode → canvas colour changes, undo.

**5.W2 · G-web · 4 h** (after 5.3) — Styles UI: four-dot style picker in Fill/Stroke/Text/Effect/Layout grid
sections, create style, edit-style popover, detach, styles list in the no-selection Design tab. *Tests:* vitest +
`e2e:styles*`.

**5.W3 · G-web · 6 h** (after 5.5) — Component/instance UI: ⌥⌘K / ⌥⌘B, purple component/instance rows and canvas
labels (P43), main-component badge, instance section at the top of the Design tab (UI3 order) with Go to main, Reset
all, Detach, missing-main placeholder + Restore; double-click into instance children selects them (Figma deep select).
*Tests:* `e2e:components*`: create, instance, override text, edit main → propagates except override, reset, detach,
undo each; command-coverage + shortcut-coverage tests extended.

**5.W4 · G-web · 6 h** (after 5.6/5.7) — Variants and properties UI: combine as variants, variant grid helper, purple
dashed set border, property editor on mains ("+" add property, "apply property" icon on layer fields), instance
property controls (dropdowns, toggles, text, instance swap with preferred values), Swap instance popover (search +
preview). *Tests:* `e2e:components` variants part (switch variant keeps label).

**5.W5 · G-web · 5 h** (after 5.9) — Components (Assets, ⌥2) and Libraries (⌥3) sections in the left rail: search,
grid/list, drag to canvas (creates instance at the drop point, auto-layout slot rule C6), publish dialog, enable
libraries, **file notifications** "Library updates available" → per-item review → accept (Figma §8, not a toast);
⌥1/⌥2/⌥3 bound (P35). *Tests:* `e2e:libraries*`.

### Wave 2 — AI on the system (G-srv, sequential after 5.6; can overlap 5.W*)

**5.11 · G-srv · 5 h** — AI vocabulary. Markup: `<Instance component="Button" variant="primary" Label="Save"/>`,
`fill="{color/action/primary}"` bindings, `style="Body"`; `get_outline` emits instances compactly (component + props
+ overrides only) and bindings by name; context gets a cached **DS digest** block (components with descriptions,
properties, preferred values; variables by collection with scopes; styles) — prefix-cache friendly (S4.1 #5 core tool
set: DS commands reachable through markup + find/run, not new always-sent tools). *Files:* `vangogh-commands/src/markup.rs`
(**holds G-core briefly**), `vangogh-ai/src/{outline.rs,context.rs,tools.rs}`. *Tests:* markup round trip for instances +
bindings, digest size budget (≤ 4k tokens for the reference DS), scope fuzz unchanged.

**5.12 · G-srv · 5 h** — Skills + evals (P5.9). Skills: `insert-instance`, `bind-tokens` / `tokenize` (replace raw
values with the nearest-scoped variable), `make-variants-states`, `extract-component`, `on-system-screen`. Eval checks
in `evals.rs`: `LibraryShare {min}` (layers that are instances or inside instances ÷ visible leaf layers in the result,
excluding the screen root and text inside instances counted once), `BoundColors {min}` (solid fill/stroke paints bound
to a variable directly or via a style ÷ all solid paints), `NoDetached`, `LintDelta {max: 0}`. Cases (≥ 12) on the
reference DS fixture: 8 screen generations (login, settings, pricing, dashboard card list, profile, empty state,
checkout, onboarding), tokenize, extract component, make states, swap variant. Each case proven to fail untouched and
pass when solved (existing pattern). *Tests:* fake-provider CI; live run at exit.

**5.13 · G-srv + G-web · 5 h** — Verify before show (D32): verification record on every draft (lint delta, contrast,
unbound colours introduced, library share, detached), streamed with the draft; ReviewPanel shows it as one calm line +
expandable findings with Fix (commands); Decision Kit rules from S4.2 (no pre-selected suggestion). *Files:*
`vangogh-server/src/{drafts.rs,ai.rs}`, `apps/web/src/editor/ReviewPanel.tsx`. *Tests:* unit (record on a known draft),
`e2e:review` extended.

**5.14 · G-srv + G-web · 3 h** (after S4.4 merged + D33) — "Restore this screen" in the Versions panel per D33:
preview, per-component opt-in rows with usage counts, one undoable transaction. *Tests:* restore with a component
changed since: default keeps today's main; opt-in restores it and updates other users.

### Wave 3 — exit

**5.15 · G-srv (+ data) · 5 h** — Build the reference DS file and the 20-screen app **through commands** (a
`vangogh` CLI script of markup + DS commands from `fixtures/ds/SPEC.md`, checked in as `fixtures/ds/build.vangogh-script`)
→ `fixtures/ds/reference-ds.vangogh` + `fixtures/ds/app-20.vangogh` (consumes the DS as a library). `vangogh ds-check <file>`
prints library share, bound-colour share, lint score, detached count. *Acceptance:* ≈30 components with variants,
2 brands × light/dark switching every screen correctly (render goldens per mode combo for 4 screens), app library
share ≥ 95 %, bound colours 100 %, lint clean; DTCG export of the DS = `fixtures/ds/tokens` (round trip).

**5.X · orchestrator + one worker · 1 day** — Phase 5 exit and hardening checkpoint:
1. `/code-review` over the phase's commits; fix findings (sequential, by group).
2. `vangogh-bench --check` incl. new `variables`, `components` (5k ≤ 16 ms); e2e:perf; bundle check.
3. **Full e2e** (`scripts/e2e-all.sh`, all old suites + `components`, `variables`, `styles`, `libraries`) and
   `scripts/gate.sh` from a clean detached worktree; fix every failure at the root.
4. **Live evals** (claude-adapter): all 12+ DS cases; **exit = every generation case ≥ 0.90 library share and 1.00
   bound colours, and the suite-wide aggregate ≥ 90 % / 100 %**; plus the 27 existing cases still pass.
5. Record numbers in `docs/gate-results.md`, tick TODO P5.*, HANDOFF Current state, demo rebuild for the user.

**Phase 5 parallelism at a glance**
```
Wave 0:  5.R ║ 5.B1 ║ 5.B2 ║ 5.B3 ║ 5.D                        (all parallel, start immediately)
G-core:  5.1 → 5.2 → 5.3 → 5.4 → 5.5 → 5.6 → 5.7 → 5.8 → 5.9(+srv) → (5.11 markup slice)
G-srv:          5.10 ───────────────────────── 5.11 → 5.12 → 5.13 → 5.14 → 5.15
G-web:               5.W1 → 5.W2 ──── 5.W3 ──── 5.W4 ──── 5.W5
lane B:              5.B4 ║ 5.B5 (after 5.2 / 5.6)
exit:    5.X (after all)
```
Peak concurrency ≈ 5 workers (G-core, G-srv, G-web, two lane B).

---

## 3. Phase 6 — architecture decisions

Guiding constraint: **local single-user mode is the default and must not change** (same binary, same folders, same
latency, same gate). Hosted mode is a deployable target tested fully on this machine.

| # | Decision | Recommendation |
|---|---|---|
| D36 **[USER]** | What "hosted" is | A **self-hostable team server**: the same `vangogh-server` binary with `--mode hosted` + Postgres + an object store, deployable on any VPS or this machine (container or native). vanGogh-operated cloud later, if ever (DIRECTION §7.1 Stage 4: "hosted cloud only if justified"). Exit tests run against it locally |
| D37 **[USER]** | Local ↔ hosted relationship | Local projects stay local. Explicit **"Move/Copy to team…"** (upload a project folder) and **"Download as local project"**; no two-way sync in Phase 6. One app can be signed in to a team server and still open local projects (two "workspaces" in Home) |
| D38 **[USER]** | Drafts and AI conversations in multiplayer (DIRECTION §7.4 #9) | **Private by default**: ghosts and sessions visible to the run's owner; an AI run appears to everyone as a collaborator (avatar "Claude · <run>", its cursor/selection) and its accepted ops are attributed; "Share session" makes one visible |
| D39 **[USER]** | Hosted AI billing | **Per-org Anthropic API key (BYO)**, encrypted at rest; no vanGogh billing in Phase 6. claude-adapter is disabled in hosted mode (personal-use terms, D10) |
| D40 | Storage seam | New crate `vangogh-store`: traits `DocStore` (snapshot get/put, op-log append with **group commit**, tail replay), `BlobStore`, `MetaStore` (users, orgs, teams, projects, files, roles, links, comments, notifications, versions, libraries, AI policy). Impls: `fs` (today's exact on-disk layout, byte-for-byte) and `pg` (`sqlx` Postgres, runtime queries, embedded migrations) + `object_store` crate (local FS in tests, S3/R2/MinIO in deploys) |
| D41 | Durability ("no acked loss") | Hosted: an op batch is committed to Postgres (`synchronous_commit=on`) **before** the ack; the actor group-commits every ≤ 5 ms tick so 50 editors cost one commit per tick. Snapshots to the object store every 200 tx / 30 s idle with the op-log tail kept until the snapshot is durable. Local: unchanged fsync'd file log |
| D42 | Client reconciliation | **Optimistic apply in the browser** (D8's original plan): `vangogh-wasm` links `vangogh-commands` (+ the installed Skia text measurer it already has); the client executes a command locally on its mirror, marks the touched properties pending, sends `Exec` with the ops' minted ids reserved from its session range; the server re-executes, and its ack carries the canonical ops; the client rolls back pending, applies server-ordered ops, re-applies remaining pending (rebase). Remote ops never overwrite a property with a pending local op (docs/10). Logic lives in `vangogh-sync` (pure Rust, simulation-tested), compiled into the wasm. Measured gain locally too (ack wait gone); bundle growth measured and lazy-loaded if > budget |
| D43 | Concurrency model | Property-level LWW, server-authoritative (docs/10), fractional indexes with session tie-break, delete wins with tombstones kept 24 h for undo, cycle-creating moves rejected. Single node per file (one actor); multi-node routing via Postgres advisory locks is designed but not built (50 editors fit one node) |
| D44 | Auth | Email **magic link** + **GitHub** and **Google OAuth** (`oauth2` crate), opaque session tokens (hashed in Postgres, HttpOnly cookie for the web, bearer for CLI/MCP); dev mailer writes links to the log. SSO later |
| D45 | Versions hosted vs S4.4 git | One `VersionStore` trait behind the Versions panel: **git** (`vangogh-versions`, S4.4) for local projects, **Postgres + object store** (snapshot per version, canonical JSON, same commit points: accepted runs, idle checkpoints, named versions; same purge semantics incl. undo stacks) for hosted. "Download as local project" exports hosted versions into the `.vangogh` git repo, so history survives the move |
| D46 | Presence | Ephemeral fan-out on the file's actor (not persisted): cursor ≤ 30 Hz, selection, viewport, tool, page, name, colour; follow = viewport subscription (Figma spotlight/observation) |

---

## 4. Phase 6 — work packages (in order)

### Wave 0 — standalone engines, all parallel (lane B), can start during Phase 5's Wave 2

**6.R · lane B (doc) · 3 h** — Figma multiplayer/share parity spec `docs/research/figma-multiplayer-parity.md`:
cursors + name tags, avatars row, click avatar = follow (spotlight), observation mode exit rules, selection colours,
Share modal (invite by email, roles can view/can edit, link access + expiry/password), comments @mentions +
notification inbox, version history panel in a team, library publish modal + updates, offline banner and reconnect.

**6.B1 · lane B `vangogh-store` (new) · 6 h** — D40 traits + `pg` impl + `object_store` impl + migrations (users, sessions,
orgs, teams, memberships, projects, files, file_roles, share_links, oplog, snapshots meta, blobs meta, comments,
notifications, versions, libraries, ai_policies, ai_keys) and **`PgHarness`**: `initdb` into `~/.cache/vangogh-pg/<tmp>`
(not /tmp: per-user quota), `pg_ctl start` on a Unix socket, `CREATE DATABASE` per test, teardown — no root, no
container. *Tests:* trait conformance suite run against both a fake in-memory impl and Postgres; group commit
throughput (≥ 5k ops/s with 50 writers); crash test (kill postgres mid-batch → only committed batches visible).

**6.B2 · lane B `vangogh-auth` (new) · 5 h** — D44 + permissions: `Role {Owner, Editor, Commenter, Viewer}` at org/team/
project/file, inheritance, `can(principal, action, resource)` as a pure function with a table test of every pair,
share links (role, expiry, optional password, revocation), magic-link tokens (single use, 15 min), OAuth flows,
session tokens (hash at rest, rotation). Uses `vangogh-store::MetaStore`. *Tests:* permission matrix, token expiry/replay,
OAuth against a mock IdP.

**6.B3 · lane B `vangogh-sync` (new) · 6 h** — D42/D43 core: protocol types (Exec with id range, Ack with canonical ops,
Broadcast, Reject, Presence), client `Reconciler` (pending queue, pending-property mask, rollback + rebase on ack and
reject), server ordering helper, offline queue serialization. *Tests:* **convergence simulation proptest** — N=2..20
clients + server over a simulated network with delay/reorder/drop/disconnect, random commands from a weighted set
(set props, move, reparent, delete subtree while another edits inside, concurrent sibling inserts): all mirrors equal
the server's document byte-for-byte at quiescence, no cycles, no acked op lost, invariants hold.

**6.B4 · lane B `vangogh-loadtest` (new, bin) · 5 h** — N simulated editors over real WebSockets with realistic mixes
(drag streams 30 Hz previews + commits, typing, property edits, AI-run-sized batches), optional latency injection
(20/50 ms RTT proxy), metrics p50/p95/p99 op round trip (send Exec → ack), presence fan-out lag, convergence check
(every client's doc hash = server's at the end), `--crash` mode (SIGKILL the server at random points, restart, verify
every acked `(session, clientSeq)` is present). Output JSON for `gate-results.md`.

**6.B5 · lane B (`deploy/`, `scripts/hosted-dev.sh`) · 3 h** — Containerfile (multi-stage, release server + built
web), `compose.yaml` for podman/docker (server, Postgres 18, MinIO), `scripts/hosted-dev.sh` (native: PgHarness-style
Postgres in `~/.cache/vangogh-hosted/`, FS object store, server `--mode hosted` on :7460, web on :5260), `deploy/README.md`
(env vars, backups = `pg_dump` + object store, TLS via a reverse proxy). *Acceptance:* `podman compose up` serves the
app; `hosted-dev.sh` works with nothing but the installed Postgres.

### Wave 1 — Lane A

**6.0 · G-web + G-core · 4 h** (first; may run at the end of Phase 5) — P6.2a: gestures write only what they change
(resize writes the changed axis; moves send deltas or touched fields only), commits rebased on acks. *Files:*
`apps/web/src/editor/canvas/*` gesture commit paths, `vangogh-commands` `node.setProperties` field-wise. *Tests:* the
stale-handle repro (6a9f282) as a unit + e2e; a two-client test (concurrent width/x edits both survive).

**6.1 · G-srv · 6 h** (after 6.B1) — Storage seam: move `workspace.rs`/`docs.rs`/`comments.rs`/`blobs.rs`/
`history.rs`/`runs.rs` persistence behind `vangogh-store`; `--mode local` (default) uses `fs` = today's layout;
`--mode hosted --database-url --object-store` uses `pg`. *Tests:* **local-mode golden** — a scripted session's
workspace tree is byte-identical before/after; the whole server test suite runs on `fs`, and a `hosted` feature run on
PgHarness; bench: local ack latency unchanged (≤ 100 ms budget, measured).

**6.2 · G-srv · 6 h** (after 6.1, 6.B2) — Hosted accounts and permissions: auth routes, middleware, orgs/teams/
projects/files REST (docs/api § Hosted, new), share links, role enforcement on every REST route, WS join (role →
read-only sync for viewers/commenters) and per message type; local mode bypasses (one implicit owner, request policy
unchanged). *Tests:* API permission matrix (every route × role), WS viewer cannot Exec, link expiry.

**6.W1 · G-web · 6 h** (after 6.2's API) — Sign-in (magic link, GitHub, Google), workspace switcher (Local · Team),
org/team/project navigation in Home, **Share modal** (6.R parity), role-aware UI (viewer: no tools; commenter: comment
tool only), "Move/Copy to team…" and "Download as local project" (D37). Local mode shows none of it. *Tests:* vitest;
`e2e:hosted-auth` (new, against hosted-dev).

**6.3 · G-srv · 6 h** (after 6.1; with 6.B3 types) — Multiplayer server: per-user attribution on ops/runs/history,
group commit before ack (D41), canonical ops in acks, id ranges per session, tombstones (24 h) and delete-wins
dropping of ops on deleted subtrees, presence channel + follow subscriptions (D46), AI runs as collaborators (D38).
*Tests:* server-side convergence with `vangogh-sync` simulation clients over real sockets; crash test (no acked loss)
on PgHarness; presence throttling.

**6.4 · G-eng + G-web · 8 h** (after 6.3, 6.B3) — Optimistic browser engine (D42): `vangogh-wasm` exports `exec(command,
args)` via `vangogh-commands` with the session id range; `packages/engine` `SyncClient` uses the `vangogh-sync` reconciler
(pending mask, rollback/rebase), DocMirror applies local predictions immediately; reject → rollback + one calm status
line (Decision Kit voice). Gesture previews (D16) stay. *Tests:* engine vitest (rebase cases), wasm test, bundle size
(lazy split if > +2 %), e2e:perf unchanged or better locally; full local e2e smoke.

**6.5 · G-web · 5 h** (after 6.4) — Offline queue + reconnect: pending ops persisted in IndexedDB, resent in order on
reconnect, offline banner, **recovery panel** for rejected ops after long offline (list, re-apply as new edit,
discard). *Tests:* e2e: go offline (route block), edit, reload, reconnect → edits land; conflicting delete → recovery
panel entry.

**6.W2 · G-web · 5 h** (after 6.3) — Presence UI: live cursors with name tags in user colours, avatars in the top bar
(Figma), click avatar = follow (viewport follows, coloured border, Esc/any pan exits), selection outlines of others,
AI collaborator avatar. *Tests:* `e2e:multiplayer` (new): two browser contexts on hosted-dev — both edit, see each
other's cursors, follow, converge.

**6.6 · G-srv + G-web · 5 h** (after 6.1 + S4.4) — Versions in hosted mode (D45): `VersionStore` trait with the git
backend (S4.4) and a Postgres/object-store backend; named versions, restore (undoable), "Restore this screen" (5.14),
purge; Versions panel unchanged; export hosted history on download. *Tests:* same version test suite on both backends.

**6.7 · G-srv + G-web · 6 h** (after 6.2) — Comments hosted + mentions + notifications: comments in `MetaStore`
(local keeps `comments.json`), `@` autocomplete of people with access (+ `@ai` unchanged), notifications table,
in-app inbox (bell, unread), email via SMTP (`lettre`; dev mailer logs), per-user notification settings. *Tests:*
API + `e2e:comments` on hosted-dev (mention → inbox → click opens the pin).

**6.8 · G-srv + G-web · 5 h** (after 5.9 + 6.2) — Published team libraries: publish to a team (permission: editors of
the library file), library list per org, subscribe in any team file, "updates available" notifications to subscribers
— reusing D31's cache-copy mechanism with the store swapped. *Tests:* publish in file A (user 1) → user 2's file B gets
the update notice → accept → undo.

**6.9 · G-srv + G-web · 5 h** (after 6.2) — Hosted AI (P6.4): Anthropic API provider as the hosted default (claude-
adapter refused in hosted mode), org API key (AES-GCM with a server master key from env), **org AI policies** (allowed
modes, scopes, budgets, models, external agents on/off) enforced in `ai.rs`, `external.rs` and `vangogh-mcp` session
start; per-org usage; Settings ▸ Organization ▸ AI. *Tests:* policy enforcement unit tests (each knob refuses
correctly), fake-provider e2e, a live smoke with the user's API key only if the user provides one (optional).

### Wave 2 — exit

**6.X · orchestrator + one worker · 1 day** — Phase 6 exit and hardening checkpoint:
1. `/code-review` of the phase; security review of auth/permissions/link sharing (`/security-review`).
2. **50 concurrent editors:** `vangogh-loadtest --editors 50 --duration 10m --rtt 40ms` against `hosted-dev` (release
   build, PgHarness Postgres, FS object store) on this machine. **Exit:** p95 op round trip ≤ 150 ms (measured at the
   client including the injected RTT), zero divergence (all 50 doc hashes equal the server's at quiescence; plus the
   6.B3 simulation at N=50 in CI), zero rejected-but-valid ops.
3. **No acked loss:** `vangogh-loadtest --crash 20` (20 SIGKILLs at random points, also killing Postgres twice):
   every acked `(session, clientSeq)` present after restart; invariants hold on every reload.
4. **Local not degraded:** full local e2e + `scripts/gate.sh` (unchanged thresholds), `vangogh-bench --check`,
   e2e:perf; local ack latency within its budget.
5. Hosted e2e: `hosted-auth`, `multiplayer`, `comments`, `libraries` on hosted-dev; `podman compose up` smoke.
6. Record in `docs/gate-results.md`; TODO P6.* ticked; HANDOFF; next-session prompt (S4.9).

**Phase 6 parallelism at a glance**
```
Wave 0:  6.R ║ 6.B1 ║ 6.B2 ║ 6.B3 ║ 6.B4 ║ 6.B5             (lane B; may start during Phase 5 Wave 2)
G-core/web: 6.0 (first)
G-srv:   6.1 → 6.2 → 6.3 ──────── 6.6 → 6.7 → 6.8 → 6.9
G-web:         6.W1 ─── 6.4(+G-eng) → 6.5 ── 6.W2   (UI halves of 6.6–6.9 follow their server halves)
exit:    6.X
```

---

## 5. Risks and how the plan contains them

| Risk | Containment |
|---|---|
| Override semantics wrong (docs/13 top risk) | D28 + the "child = source ⊕ overrides" property test, Figma REST fixtures, 5.R hand checks by the user |
| Derive passes (variables → styles → instances → layout) blow the 16 ms / 4 ms budgets | Benches land with 5.2 and 5.4, before UI; incremental dirty sets like D15's layout chains |
| Materialized instances bloat files and sync | Measure on `app-20.vangogh`; children carry only `instanceSource` + resolved props; JSON canonical zstd (D35) |
| Optimistic apply diverges (nondeterministic commands: text measurement, ids) | Server's canonical ops always win; ids from the session range; text measured by the same Skia build; 6.B3 simulation |
| Hosted work degrades local | `--mode local` default, byte-identical workspace golden (6.1), unchanged gate at 6.X |
| Feel regresses as Phase 5 lands (DIRECTION risk 15) | e2e:perf + hitch measurement at 5.X |

## 6. Decisions that need the user
D33 "Restore this screen" semantics · D34 reference DS brands (use ankit-site's Tailwind theme as Brand "Site") ·
D35 JSON canonical file container · D36 self-hostable team server first · D37 local ↔ hosted = explicit move/copy, no
two-way sync · D38 drafts/AI sessions private by default in multiplayer · D39 BYO org Anthropic key, no billing.
Plus the UNCONFIRMED Figma behaviours from 5.R and 6.R (hand checks). Everything else the orchestrator records and runs.
