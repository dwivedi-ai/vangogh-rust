# Harness execution and adapter ownership

See also · [Product decisions and engineering standards](../engineering-standards.md)

## 1. How a run earns automatic application

Keep execution, evidence and the person's decision separate. The existing session log holds the original request, steering, scope and input revision. The run's `work` receipt records the stop reason, work state, optional commitments, remaining items, resolutions and base revision. The existing run status records whether a person kept, rejected or undid the draft.

| Work state | Meaning |
| --- | --- |
| Answered | No staged change. An answer alone provides no evidence of edits. |
| Checked | An explicit finish passed the host's current draft checks. Automatic application still needs the usual permission, scope, image, destructive-change and revision checks. |
| Partial | Work stopped early, has a pending update, lists outstanding tasks or lacks targets for a recorded commitment. |
| Unverified | The evidence is missing, stale or insufficient. Keeping edits manually is a separate decision. |

`crates/vangogh-ai/src/completion.rs` owns this decision. `verify.rs` binds evidence to the document version, staged operations and rules. The server checks the base and policies again at commit. A second finish cannot turn the same blocker into a checked change. Calls after an accepted finish are paired with skipped results. A natural stop with edits leaves a reviewable draft. A disconnected external client cannot submit a normal finish on the person's behalf.

Use `track_work` for a concrete promise. Give it a stable local ID and expected outcome, then update that ID with the resulting layer IDs. A finish can report `remaining` and the previously open IDs it `resolved`. `crates/vangogh-server/src/sessions/work.rs` derives the open list from durable receipts. Use the same session, file, project and runtime. The next scope must cover the previous scope. A runtime switch does not silently send old prompts to another provider. Rejection and undo invalidate the corresponding resolutions. Older logs without evidence cannot authorize automatic application.

The transcript surfaces open items, target links and a Continue action for the latest eligible kept or completed design run. Continue requests review on the current document and preserves the original routing and scope. It does not replay a mutation log. Code jobs, research and external clients have their own entry points.

**Limits.** A recorded layer ID proves existence. It cannot prove that a list is useful, a screenshot is real or spacing is intentional. Commitments are optional. The host does not reliably infer every implicit requirement from prose. Already executed native actions can have effects outside the draft. A reply to a code comment cannot establish that a build passed.

## 2. Add a runtime

The dependency direction is `vangogh-ai → vangogh-runtime ← vangogh-adapters`. The host owns permissions, document commands, verification, persistence and review. Adapters own model defaults, native protocols, credentials, private replay handling, progress decoding and process lifecycle. The server and CLI assemble the installed runtimes at build/startup time.

1. Implement `vangogh_runtime::provider::Adapter` in an independent crate or a directory under `crates/vangogh-adapters/src/`. Supply a stable unique `id()` and async `send(&self, &Request, SendCtx<'_>, &mut Events<'_>) -> Result<Turn, ProviderError>`. Use `Turn::answer` or `Turn::calls` for simple replies. Pair tool calls by ID. Keep transport, configuration, translation and tests together.
2. Declare supported capabilities, label and default model. The server and CLI both take the default from `default_model()`. Implement optional hooks only where supported. Test cancellation, continuation notices, lost connections, private history redaction, accounting and finalization for any features claimed. Declare private environment names in the adapter's own manifest and include it in `environment.rs` for bundled child processes.
3. Declare what each native tool does. Its start (`StreamEvent::ToolUseStarted { native }`) and its receipt (`StreamEvent::Native { action }`) carry a `NativeAction`: an effect (`Files`, `Web` or `External`) and a short label. The host and the editor group receipts, label progress and count research sources by the declared action, never by the tool's name. An unrecognised native tool is `External`, labelled with its own name.
4. Install it as a `vangogh_runtime::controls::Installation`. Use `Embedded(provider, status)` when nothing needs managing, or `Managed(provider, controls)` with a `RuntimeControls` implementation (`supervise`, `health`, `login`, `billing`, `shutdown`) for process lifecycle, account, login and billing. The adapter reports a `RuntimeStatus`, including `plan`: `Personal`, `Metered`, or `None` when unknown. The editor selects a runtime by itself only when it reports a personal plan, and labels a metered one. Register it as `AdapterConfig::from(installation)` in the registry in `crates/vangogh-server/src/adapters/startup.rs`; the bundled installers are `claude::{install_bridge, install_managed, install_api}`, `codex::install` and `demo::install` in `vangogh-adapters`. The first entry is primary. Duplicate IDs fail closed. A session whose runtime the server did not register gets the stateless defaults (`Capabilities::default()`: no resume, no fork).
5. For CLI and eval distribution, register the constructor in `crates/vangogh-cli/src/adapters.rs`. Native launcher recipes belong under `scripts/adapters/`. Model selection works from server descriptors. Add optional branding, account controls and custom native request presentation in `apps/web/src/adapters/`.
6. Run `python3 scripts/check-crates.py`, the Rust suites, browser typecheck and Vitest. The check fails on an agent name or protocol literal in production code anywhere outside `crates/vangogh-adapters/`, `apps/web/src/adapters/` and the two composition roots above, and tests itself on a synthetic tree first. See `a_third_runtime_needs_only_registration` in the server provider tests. Exercise simultaneous discovery, use an unrelated runtime, remove it and reopen its sessions. Missing pins must remain explicit. Never silently substitute a paid runtime.

The source check catches known native names and protocol literals in production code. Cargo checks the dependency direction. Neither test can establish that a new protocol is completely neutral. Review changes to the shared contract against a second, dissimilar implementation. Keep legacy replay and private native payloads opaque to host policy.

## 3. Finding and moving related work

On a large file, the first message includes a board map and excerpts ranked by explicit IDs, words in board names and recent work. Recent targets come from a previous applied run in the same open file, project, session and runtime. This hint needs no transcript replay. The host checks visibility before using it. It cannot enlarge write scope.

* Use `get_outline` with `view: "map"` and the returned offset to page through boards, including boards inside sections. Pass `roots` for related subtrees or `view: "compare"` to compare shown attributes against the first ID. Use `get_node` for exact data. `ifRevision` suppresses unchanged output after evaluating the read. Its digest identifies the response, so it cannot certify the entire document.
* Use `node.organize` with ordered groups of `from`, `ids`, `parent` and optional `position`. Positions refer to children remaining after removing all movers. Supply a single ordered block per destination. Stale parents, duplicate movers, cycles, invalid positions and out-of-scope edits reject the whole plan. Existing row IDs, children and undo history survive.
* The planner separates direct edits from recorded instance override metadata. A command writing a wired property still needs permission on its owner. The derived suffix cannot be supplied by a tool caller.

## 4. Design decisions

The server reads approved decisions after expanding scope. Direct matches precede readable containers, component sources, thread, file and project preferences. Nearer containers outrank more distant ones, even when a broader rule is newer. A restricted request receives only matching layer IDs from multi-layer decision scopes. Entries retain their decision ID, wording, scope and available provenance. The host excludes retired entries, indicates omissions and keeps local exceptions scoped. Nearby siblings are examples identified by a shared source, role or exact name. They have no authority to create project rules. Explicit requests still control the current task.

## 5. Design to code

A width or height binding travels separately from the measured layout box. CSS, React and Tailwind use the same export names and unit information as the token theme. Numeric tokens consumed as lengths acquire a pixel unit once. Hug, fill and responsive constraints retain precedence over fixed sizes. SwiftUI and Compose report fixed size fallbacks and keep the source token name next to the resolved value. The session row places title and time on a shared grid baseline. The metadata spans both columns.

## 6. Verification

`get_snapshot` can crop to a descendant of the requested node, with optional padding and scale. The native renderer draws the parent context directly into the requested region. An unmarked view needs no temporary document edits. The receipt identifies the exact base and staged operations. The next write invalidates the visual reference. A screenshot records pixels, not approval or proof of visual quality.

Immediate and final lint checks use the same matching logic. Worsening measured text clipping or contrast is a regression even if the same layer already failed the rule. Changes to advisory line length alone do not become blockers.

## 7. Regression checks and remaining work

Use synthetic fixtures only. Run the workspace browser case against a disposable development server.

| Check | Coverage |
| --- | --- |
| `cargo test -p vangogh-ai design_workflow` | 80 earlier boards, late Home and both themes, scoped reads and overrides, one transaction for 38 rows with previews, stale retry, undo and snapshot invalidation |
| `cargo test -p vangogh-server guidance::tests` | Scoped exceptions, retirement, unrelated decisions, Unicode and budget handling |
| `cargo test -p vangogh-mcp --test protocol` | Recheck project policy before reusing an outline revision, including when policy changes during a session |
| `cargo test -p vangogh-codegen --test fidelity --test typecheck -- --ignored` | Chrome geometry, an exported control switching from 32 to 24 through the theme alone, and strict TypeScript checks on generated React and Tailwind files. CI runs these explicitly |
| `pnpm --dir apps/web e2e:sessions` | Home with 0, 1, 2 and 19 sessions, project groups, proposal images, paging, keyboard focus, selection, empty search, narrow navigation and baseline measurements across density and theme |

Remaining work includes durable target lookup for cold history, aliases for newly created destinations in a single plan, automatic conflict detection between project decisions, native live theme bindings, broader state coverage and end-to-end timing and cost comparisons with consented provider runs. The deterministic cases exercise host behavior. They cannot measure how often a particular model chooses the right action or how many corrections a person will need.

### Baseline for steps 3 and 7

The isolated server history tests on December 15 used generated data and a debug build. These are observations from one run, with no before/after speed claim.

| Fixture | First read or index rebuild | Subsequent operation |
| --- | ---: | ---: |
| 100.3 MB conversation log | 100.7 MB read | 339 KB read for a follow-up |
| 11,000 rows across a fork chain | 63.2 MB read for the latest page | 115 KB read for a warm page |
| 100 sessions after restart | 95.1 MB read | 67 KB read for the warm list |

Measure cold reads and the cost of deriving open items during run registration separately. Existing indexes already make warm reads economical. If full-history scans dominate start time, extend the existing rebuildable indexes and test invalidation on branch, reject, undo and restart. Retain the run log as the source of truth. Reproduce with `cargo test -p vangogh-server --lib -- --ignored --test-threads=1 --nocapture`.
