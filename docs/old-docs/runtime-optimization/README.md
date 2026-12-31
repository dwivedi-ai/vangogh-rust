# AI runtime optimization — research (planned)

**User request (2026-10-17, session 6):** "a bold and crazy research on optimizing the AI runtime, I would love to
explore ways we can do it. Note it down separately in docs/runtime-optimization and we will research there later."
Plus: a quick precursor pass by a subagent now.

## Status
- **Precursor:** `PRECURSOR.md` — a quick, code-reading-only pass (no live model calls). It maps where time and tokens
  go in vanGogh's AI runtime today and lists bold ideas worth the full research. It is a starting point, not decisions.
- **Full research:** not started. A separate session, run like the Lens engine programme
  (`docs/research/lens-engine/`: brief → tracks → review → decisions the user picks). It starts when the user says so.

## Scope (what "the AI runtime" means here)
The path from a user's ask to changes on the canvas: `crates/vangogh-ai` (agent loop, tools generated from the command
registry, context/snapshots, skills, verify), `crates/vangogh-server` (`ai.rs`, `runs.rs`, sessions, drafts), the provider
link to `tools/claude-adapter`, and the web side that shows runs. Speed (time to first visible change, total run
time), tokens/cost, and quality all count; quality can't drop to buy speed.

## Rules for the full research
No live model calls or live evals unless the user allows them; measure from code, recorded runs and offline benches.
Ideas end as options with evidence and costs, for the user to choose.
