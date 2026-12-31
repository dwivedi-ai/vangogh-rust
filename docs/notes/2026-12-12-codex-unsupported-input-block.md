# "Codex: unsupported input block" on a follow-up prompt (2026-12-12)

Status: **fixed in the working tree, not committed** (branch `harness-hardening`).

## What was seen

With the Codex provider (`pnpm dev:server:codex`), the second prompt in a chat session failed with
`Codex: unsupported input block`.

## Cause

1. A run's history ends with a user message of `tool_result` blocks: the driver answers the last
   tool calls (`agent.rs`, `d.answer(results)`) before `d.finish()`. A run stopped by a budget ends
   the same way ("not run" results).
2. The next prompt is merged into that message (`conversation()` in `driver.rs` merges
   same-role messages), so the last message is `[tool_result…, text]`.
3. Codex keeps no conversation, so each run starts a new thread and replays the history
   (`codex.rs`). Earlier messages went through `append_history`, which turns tool blocks into
   text; the **last** message went straight to `input_block`, which accepts only `text` and
   `image` and rejected the `tool_result`.

Not new in the harness-hardening commits: the merge and the replay were already in `3c6a1ab`.
The Anthropic API and claude-adapter take `tool_result` blocks natively, so only Codex hit it.

## Fix

`crates/vangogh-ai/src/codex.rs`: the last message's blocks also go through `append_history`.

Test `a_follow_up_prompt_after_a_finished_run_starts_a_turn` fails with exactly this error without
the fix and passes with it; all 149 `vangogh-ai` unit tests pass.

## To do

1. Commit the fix.
