# AI runtime optimization — precursor (quick pass)

*2026-10-17. Code reading and offline measurement only: no model calls, no live evals, the adapter was not started.
A starting point for the full research, not decisions. Every number is labelled **measured** (computed today from
the code or the `vangogh` binary), **recorded** (from earlier live runs written up in
`docs/research/ai-design-loop.md`, "ADL" below) or **estimated** (reasoning, to be checked).*

## 0. Where we start from

The runtime has already had one optimization round (ADL §10, S4.1, 2026-10-15): the run ends at `finish` (the
closing request moved off the critical path), writes return their own check, and the model sees a small core tool
set. Recorded on 11 eval cases: median send→suggestion **11.8 s → 5.9 s**, model requests 3 → 1, prefix
**90.7k → 9.7k tokens**, prompt tokens per run 274k → 10k, 28/28 suite pass. Still open from that study: #3 forgiving
markup (partly done since — aliases and the component-as-tag error), **#4 streamed ghosts** (not built), per-request
timing in the run log (not built), bounded reads (not built).

So the low-hanging fruit is gone for small edits. What is left is (a) the fixed per-run cost (process start,
time to first token, thinking), (b) **output tokens on generations**, which dominate the big runs, and (c) time to
*first visible* change, which barely moved (5.1 → 4.3 s recorded; generations still show nothing until a whole
`markup_apply` has been written).

## 1. Where time and tokens go in one run today

### 1.1 The path

1. **Server prepares** (`crates/vangogh-server/src/ai.rs:489` `prepare`): policy, skill, draft (copy-on-write, 2.4 µs),
   the design-system digest on a blocking thread (`ai.rs:640`), autoloaded skills (`ai.rs:651`), session history
   (`ai.rs:451`). Then waits for the previous run's closing request if it is still in flight (`ai.rs:1211-1213`,
   recorded 2.0 s when a follow-up is sent the moment the card shows).
2. **First message** (`crates/vangogh-ai/src/context.rs:132` `build_first_message`): outline of the scope (depth 8)
   plus the enclosing screen (depth 2), or the whole file at depth 3 with no scope; the page's style digest;
   comments; scope rule; task. **No size cap** on this message.
3. **System prompt** (`agent.rs:640` `system_prompt`): `SYSTEM` + autoloaded skills + DS digest + invoked skill.
4. **Tools** (`agent.rs:661` `model_tools` → `tools.rs:191` `model_defs`): 7 vanGogh tools + 7 core commands +
   `find_commands` / `run_command`.
5. **Model turn** (`agent.rs:408-447`): `provider.send` streams; vanGogh only forwards text deltas, "thinking" and the
   *name* of a starting tool (`agent.rs:425-429`). Tool input deltas are accumulated (`messages.rs:197-198`) but
   nothing acts on them until the turn ends.
6. **Adapter** (`tools/claude-adapter/src/claude_adapter/runner.py`): first request of a run spawns
   `claude -p … --include-partial-messages --input-format stream-json` (`runner.py:41-53`), with
   `--resume <id> --fork-session` for a continued session (`runner.py:683`). Tool calls park the CLI inside the MCP
   stub's `tools/call` until vanGogh's next request delivers results — one process per run, not per turn. The adapter
   strips vanGogh's `cache_control` marks (`translate.py:73`); Claude Code does its own (1-hour) caching.
7. **Tool loop** (`agent.rs:504-596`): calls run sequentially, each in milliseconds: plan → scope check → lint the
   touched layers before → `draft.apply` → check after (`check.rs`, capped at 2,500 chars) → `ai.draft` delta
   broadcast per call (`ai.rs:1221-1230`) — that is the ghost.
8. **Finish** (`agent.rs:604-624`): run ends; the closing request is built and sent after the card shows
   (`ai.rs:1259-1281`). Verification (`verify_in_background`, `ai.rs:1474`) lints the draft against live.

### 1.2 Sizes (measured today, `target/debug/vangogh commands --json`, chars → tokens at ≈3.5 chars/token)

| Piece | Size | Notes |
|---|---:|---|
| Registry commands the AI can call | **133** (was 80 in ADL) | the long tail grew 66 % since the core-set change |
| All 133 schemas if listed | **571 KB ≈ 160k tokens** | what the prefix would be without the core set; six schemas are ≈58 KB each (`node.paste`, `instance.create`, `library.swap`, `instance.swap`, `library.import`, `library.update`) |
| The 7 core command tools | **11.0 KB ≈ 3.1k tokens** | `markup.apply` alone is 6.8 KB (6.1 KB of description = the markup guide) |
| `find_commands` description's name list | 2,254 chars, 126 names | grows linearly with the registry, in every request |
| `SYSTEM` (`agent.rs:277`) | 3,422 chars ≈ 1.0k tokens | |
| `design-sense` skill (autoloaded on design runs) | 4.6 KB ≈ 1.3k tokens | all 20 built-in skills together: 28 KB |
| Prefix as the model reads it | **≈9.7k tokens** recorded (ADL §10) | incl. Claude Code's own ≈600 tokens |
| Prefix with the reference design system | **≈18k tokens** estimated | from ds-onboarding's single 18k-token request (ADL §11) ⇒ digest ≈ 8k tokens |
| First message | 0.1–3k tokens recorded; up to ≈15k for the 335-layer file's whole outline | uncapped (see 1.1 step 2) |
| Write result | median 30 chars recorded (pre-check); check now ≤ 2,500 chars | |
| `get_snapshot` | ≈1.5k tokens recorded | budget 8 per run (`agent.rs:37-38`) |

**A landmine found:** `find_commands` with an exact name, and a `run_command` that fails with `invalid_args`, append
the command's schema up to `FULL_SCHEMA_CHARS = 60_000` chars (`tools.rs:278`, `tools.rs:212`, `agent.rs:843-850`).
For the six ≈58 KB schemas that is **≈16k tokens** dropped into the conversation, kept in the session history and
re-read by every later request of the session. Not seen in the recorded logs; likely as DS/library work grows.

### 1.3 Time (recorded, ADL §2 and §10; split is estimated)

Turn cost fit over 227 turns: **≈2.2 s fixed + 7.3 ms per output token** (≈137 tokens/s). Thinking was 28 % of output
tokens; vanGogh never sets effort (`output_config: None`, `agent.rs:415`), though the adapter supports `--effort`
(`translate.py:307-311`).

| Phase | Small edit ("make it green", 1 request, ≈5.9 s) | Screen generation (bakery site, 86 s pre-fixes) |
|---|---|---|
| Server prepare + DS digest + skill | < 0.1 s (est.) | < 0.1 s |
| Wait for previous closing | 0 (or ≈2 s on an immediate follow-up) | same |
| CLI spawn + `--resume` | **≈1.2 s median, 4–7 s outliers** | same |
| Time to first token | ≈1–2 s (bounded by the 2.2 s intercept) | same |
| Thinking + output | ≈1.5–2.5 s (≈250 output tokens) | **≈23 s per `markup_apply` turn** (3,300–3,600 tokens) |
| vanGogh tool execution + check | ≈0.1 s | ≈0.1 s |
| First visible change | **≈4.3 s** (after the whole turn) | **≈24 s** (after the whole markup) |
| Closing request | off path (2.2–2.4 s in background) | off path |

So: for small edits ~40 % of wall time is fixed overhead before any token (spawn + TTFT); for generations ~90 %
is output-token generation, and the canvas is empty for all of it.

## 2. Ideas, safe to crazy

Win columns: **TTFV** = time to first visible change, **Total** = send→suggestion, **Tok** = tokens/usage, **Q** = quality.

### A. Safe (days; mostly ours)

| # | Idea | Expected win | Evidence / reasoning | Cost / risk | Offline test |
|---|---|---|---|---|---|
| A1 | **Instrument first.** Persist `RunOutcome.requests` (per-request ms, prompt/output tokens), `first_change_ms`, TTFT and spawn time in the run log and `vangogh eval --json` | Makes everything below measurable | `RunUsage` (`runs.rs:30`) keeps only input/output totals; ADL had to join CC's private transcripts by timestamp | Small | Unit test the record; replay fake provider |
| A2 | **Cap the schema dump.** Lower `FULL_SCHEMA_CHARS` (60k) to ≈4–6k, summarise big `$ref` schemas (the 58 KB ones embed the whole Node schema) | Avoids ≈16k-token history jumps | §1.2 landmine | Small; the model may need a second lookup | `find_commands("instance_create")` length test |
| A3 | **Bound the first message and `get_outline`** (size budget with the existing `{/* … N more */}` marker) | Tok on big files (15k → ≤4k); TTFT slightly | First message is uncapped (`context.rs:142-170`); ADL §4 open item | Small; model reads more on demand | Outline of large fixture under budget; eval pass rate |
| A4 | **Prefix stability audit.** Order: tools → `SYSTEM` → loaded skills → DS digest → invoked skill. Anything per-run (skill choice, DS edits) after the stable parts; check Claude Code's date/env block doesn't bust cache daily; consider moving `find_commands`' growing name list out of the tool description | Keeps cache hits ≈100 %; matters most on the API path | Adapter strips vanGogh's `cache_control` (`translate.py:73`); the invoked skill block sits after the DS digest, so different skills share only up to the digest | Small | Hash each prefix segment across eval cases; count distinct prefixes |
| A5 | **Effort per run** (`output_config.effort` low/medium for scoped small edits, default for generation) | Small edits −0.5 to −1.5 s (thinking = 28 % of output) | Adapter already maps `--effort` | Q risk on "small" asks that aren't | Needs live eval later; offline: classify the 40 eval prompts by the rule and see which would get low effort |
| A6 | **Deterministic fast paths**: lint "Fix", chips like "make it the same color as X", swaps, renames by rule — run the registered command with no model | ≈9 s → < 0.1 s for those edits | Lint findings already carry a fix command (ADL §3.9) | Small; must stay a reviewable suggestion | Unit tests per path |

### B. Bold (weeks; ours + the adapter)

| # | Idea | Expected win | Evidence / reasoning | Cost / risk | Offline test |
|---|---|---|---|---|---|
| B1 | **Streamed ghosts**: parse complete elements out of `markup_apply`'s streaming input (`messages.rs:197`) and stage them into a *preview* draft as they close; the final call replaces the preview | Generation TTFV **≈24 s → ≈3–5 s** (est.); total unchanged | Adapter already forwards `input_json_delta` (`events.py:99`); one markup turn is ≈23 s of output | Medium: partial JSON-string parsing, preview ≠ final if the call fails | Replay a recorded markup stream through the fake provider at 137 tok/s, log ghost times |
| B2 | **Warm CLI pool / pre-spawn on intent**: spawn (and `--resume`) the CLI when the composer gets focus or the user starts typing; keep one warm process per active session | −1.2 s median per run, removes the 4–7 s outliers | ADL §1.3, §3.8 | Adapter complexity; idle processes; must honour cancel + terms | Adapter unit test with a fake `claude` binary measuring spawn-to-ready |
| B3 | **Output-token diet for generation**: terser markup (defaults omitted, shorthand attrs, style/variable refs instead of literals, components instead of trees), and teach it in the `markup.apply` guide | Each 1,000 output tokens saved ≈ −7.3 s; a 3.4k-token screen → ≈2k is ≈ −10 s per turn | Output time is ~90 % of generations; DS runs already use `<Instance>` and `{variable}` | Medium; Q risk if terseness hides intent | Offline: re-encode recorded eval markups in a terser dialect, count tokens (tokenizer-free proxy: chars/3.5) |
| B4 | **Plan-then-fan-out generation**: one fast turn writes the skeleton (sections with ids); N parallel requests each fill one section into its own subtree; vanGogh merges into one draft | Generation total ≈ sum → ≈ max of sections (a 4-section screen 23 s → ≈8–10 s, est.) and early ghosts per section | Commands are scoped per subtree already (write scope, `check_scope` `agent.rs:1122`) | High: N× processes/usage, cross-section consistency (spacing, style), adapter concurrency limits | Offline: split recorded markups by top-level child, measure per-section token share |
| B5 | **Model routing by a deterministic classifier** (scope size, verbs, skill): Haiku-class + low effort for scoped property edits, big model for generation/critique | Small edits ≈ −1 to −2 s (est.); lower usage | ADL §3.7; doc 17:106 already plans "fast model for quick fixes" | Q on misrouted asks; subscription rules per model | Offline: label eval prompts, measure classifier agreement with a human label |
| B6 | **Session hygiene**: fresh CLI session + vanGogh-written digest past ≈100k tokens; never fork-resume giant sessions | −0.4 s/turn above 110k recorded; usage | Prompts reached 235k in a long session (ADL §2.5) | Loses nuance | Replay session histories, measure token counts before/after digest |
| B7 | **Speculative local ghost**: for recognisable asks ("make it blue", "bigger title"), apply a deterministic guess instantly as a ghost while the model runs; the model's call replaces it | Perceived TTFV ≈ 0.1 s for a slice of edits | Same parser as A6 | Flicker when the guess is wrong; must be clearly provisional | Offline: run the guesser on eval prompts, measure match vs the model's recorded ops |

### C. Crazy (research bets)

| # | Idea | Expected win | Why it might work / not |
|---|---|---|---|
| C1 | **Start the run while the user types** (debounced speculative run on the draft prompt, discarded if the prompt changes materially) | TTFV could go to ≈0 on send | Costs usage on every abandoned prompt; may feel presumptuous; terms of the subscription path |
| C2 | **Sketch-then-refine**: a fast model draws a wireframe ghost in ≈2 s, the design model refines it in place | Generation TTFV ≈ 2–3 s | Doubles usage; refinement may fight the sketch; B1 gets most of the win more cheaply |
| C3 | **Prompt→markup cache / retrieval of past accepted results** (per project, keyed by DS + intent embedding) offered as a starting point | Repeat asks become near-instant | Low hit rate for real design work; risk of sameness |
| C4 | **Design-system retrieval instead of the full digest** (embeddings over components/variables) | Prefix 18k → ≈10k for large systems | Only pays once digests pass ≈10k tokens; the digest is cached anyway (cost is mostly usage, not time) |
| C5 | **Local small model** for routing, intent parsing, or as the B7 guesser | No network for classification | Install weight; quality of tiny models on design intent unproven; a rule classifier may suffice |
| C6 | **A "batch" meta-tool / programmatic tool calling** (model writes a short script of commands) | Fewer turns for long-tail multi-step edits | `markup_apply`'s patch form already batches most of this; API-only feature on the cloud path |

### Dead ends (as far as this pass can tell)

- **Faster Rust tools / snapshot rendering / parallel tool execution in a turn** — tool round trips are ≈0.1 s, calls run in ms (ADL §2.6, §7).
- **Shrinking `SYSTEM` or the first message for speed** — ≈1k and 0.1–3k tokens next to cached prefixes; cap them for *size safety* (A3), not latency.
- **Re-listing more tools** — the registry is 133 commands / ≈160k tokens; the core set is the only sane shape.
- **Direct Anthropic API in local mode to skip the CLI** — not allowed on the subscription (doc 17); B2 is the in-terms fix.
- **Speculatively executing the model's next tool call** — tools are cheap; the model's turn is the cost.

## 3. Top 5 to research first

| Rank | Idea | Why first | Expected win |
|---|---|---|---|
| 1 | **B1 streamed ghosts** (+ A1 instrumentation as its prerequisite) | Biggest perceived-speed gap left; plumbing half exists | Generation first visible change ≈24 s → ≈3–5 s |
| 2 | **B3 output-token diet for generation** | Output tokens are ≈90 % of generation time; every 1k tokens ≈ 7.3 s | ≈ −30–40 % of generation turn time (est.) |
| 3 | **B2 warm / pre-spawned CLI** | The largest fixed cost on small edits, plus 4–7 s outliers | −1.2 s median per run; outliers gone |
| 4 | **A5 + B5 effort and model routing** (rule-based) | Cheap knob, adapter already supports it | Small edits ≈5.9 s → ≈4 s (est.); less usage |
| 5 | **B4 plan-then-fan-out** (the "crazy" one worth a prototype) | Only idea that cuts generation *total* time substantially | Multi-section screens ≈2–3× faster (est.), at higher usage |

Close behind: A2 (schema dump cap — cheap safety), A6/B7 (deterministic and speculative local edits).

## 4. Open questions for the user

1. **What matters most:** time to first visible change, time to the suggestion card, or usage on your subscription?
   (They pull in different directions: fan-out and speculation spend usage to buy time.)
2. **Usage headroom:** is spending more usage for speed acceptable (warm processes, parallel section requests,
   speculative runs while typing)? If so, roughly how much?
3. **Models:** may the runtime route small edits to a faster/smaller model, or should every run use the model you pick?
4. **Provisional ghosts:** is it OK for the canvas to show a ghost that may change or vanish (streamed or guessed
   before the model confirms), if it is clearly marked as in-progress?
5. **Live measurements:** may the full research run live evals through its own adapter instance (as ADL did), and with
   what budget?
6. **Cloud/API mode:** should the research also cover the direct-API path (prompt caching control, tool search,
   programmatic tool calling), or local adapter mode only for now?
