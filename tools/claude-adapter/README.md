# claude-adapter

> **Vendored copy in vanGogh** (`tools/claude-adapter/`, version `0.1.0+vangogh.4`). It adds
> native project runs, permissions, design tools, model discovery and session recovery to upstream
> [dwivedi-ai/claude-adapter](https://github.com/dwivedi-ai/claude-adapter). See
> [VENDORED.md](VENDORED.md) for the local changes and how to update from upstream.

vanGogh drives the unmodified, locally installed Claude Code CLI. The same code also provides
a standalone Messages adapter for an explicitly configured API or cloud account.

## Credentials and billing

In your personal local editor, select Claude Code to run the installed, unmodified
[`claude -p`](https://code.claude.com/docs/en/headless) with streaming JSON. Claude Code owns your
[sign-in](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use).
The editor can ask the CLI to start sign-in. The bridge never requests, extracts or transfers login tokens.
The CLI's [plan limits](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan)
and [usage credit settings](https://support.claude.com/en/articles/12429409-manage-usage-credits-for-paid-claude-plans)
apply. To avoid extra usage charges, turn off usage credits in your Claude account before sending a prompt.
vanGogh never enables credits. The CLI reports usage asynchronously. When it reports active overage,
vanGogh stops the run and blocks further requests until recovery. It cannot prevent charges already incurred.

The editor supervises a private loopback child. A personal turn at `/v1/adapter/turn`
requires its ephemeral secret, a run ID and a project. The CLI reports its sign-in via
`claude auth status --json`. After project trust, the bridge repeats that check in the
working folder. The actual CLI process must confirm the same personal plan with Fast mode
off before receiving the prompt. The bridge accepts the CLI's first-party Pro, Max and Ultra
plan labels. Its local checks exclude Team, Enterprise, token, API key and cloud overrides
from this path. These checks can stop a request before it reaches Anthropic.
There is no automatic billing fallback.

[Anthropic's developer guidance](https://support.claude.com/en/articles/13189465-log-in-to-your-claude-account)
and [Agent SDK guidance](https://code.claude.com/docs/en/agent-sdk/overview) apply to products for
others. Do not use the local integration to offer Claude.ai authentication, pool or resell
usage, or route other people's requests through your plan.

### Standalone Messages adapter and optional metered accounts

These requests can incur charges. For the standalone adapter, choose one provider with
`CLAUDE_ADAPTER_PROVIDER` before starting the server.
Configure credentials in your own environment or cloud profile. Do not put
credentials in prompts, files in the project, command arguments or the
Messages body.

| Provider selection | Required configuration |
| --- | --- |
| `anthropic` | For embedded requests, a Claude Code API key or native `apiKeyHelper`, or a temporary [Console](https://platform.claude.com/) key. Standalone API calls require `ANTHROPIC_API_KEY`. |
| `bedrock` | `CLAUDE_CODE_USE_BEDROCK=1` and your [Amazon Bedrock configuration](https://code.claude.com/docs/en/amazon-bedrock). |
| `vertex` | `CLAUDE_CODE_USE_VERTEX=1` and your [Google Cloud configuration](https://code.claude.com/docs/en/google-vertex-ai). |
| `foundry` | `CLAUDE_CODE_USE_FOUNDRY=1` and your [Microsoft Foundry configuration](https://code.claude.com/docs/en/microsoft-foundry). |

The adapter checks `claude auth status --json` in the target directory with
the selected environment before it starts each CLI generation process. An
unrecognized method, mismatched provider, failed probe or subscription login
blocks the operation. There is no fallback to another provider. The check
confirms configuration only. A provider may still reject invalid credentials
or a model request. The process environment allowlist is documented in
[VENDORED.md](VENDORED.md).

Keep the server private on loopback. Set `CLAUDE_ADAPTER_API_KEY` to protect
the local HTTP endpoint. This is a separate client secret. A trusted
project can load CLI settings, hooks, integrations and native tools. The
embedded editor asks for project trust before entering an unrecognized
folder. Ordinary API calls without a project
header run in an isolated directory with only requested tools enabled.

## Inside vanGogh

Start the server once. The packaged server includes the bridge interpreter. Source builds
use uv and Python 3.12 or later with SQLite support. **Settings → AI** displays both
runtimes. **Connect a metered account** is optional. Interactive consent and a temporary
Console key last across tabs until disconnect or restart. Existing launch settings apply
again at restart.

When the installed CLI reports that you are signed out, **Open Claude Code sign-in in your browser**
asks that CLI to start its own [personal sign-in](https://code.claude.com/docs/en/authentication).
It runs `claude auth login --claudeai` on your desktop. Only this action opens the browser.
Finish there and return to vanGogh. You can cancel in Settings. After three minutes the
bridge stops waiting for the CLI. A failed browser callback requires another sign-in attempt.
The editor cannot accept a manual authorization code.

With **Configured by Claude Code**, the managed bridge omits `--model`. This preserves
[native model selection](https://code.claude.com/docs/en/model-config), including the previous
model on a resumed session and any applicable environment override. The literal `default` alias
is a separate, explicit choice. Choose a specific model to see its reported effort levels.

Before resuming a project, vanGogh checks the local Claude session binding. If the project
moved, the Lens root changed or the binding is missing, your next Send starts a fresh CLI
session with up to five recent project outcomes. The original transcript stays local. A
damaged index, a change during launch or an actual CLI refusal stops the request.
vanGogh never retries an uncertain submission automatically.

The supervised bridge keeps a private `sessions.sqlite3` index in its local data
directory. Claude Code owns the transcript. The bridge needs a session handle
and digests to match a profile, project and exchange. On first use it imports
eligible records from the previous `sessions.json` without changing that file.
Keep `sessions.v1-imported` alongside the database to prevent old entries from
reappearing after a reset. See [migration and recovery](VENDORED.md#managed-session-index).

Select Claude Code, a model and an optional effort in the composer. Discovery checks
the installation, sign-in and configuration. The provider checks actual access at run time.

The embedded path loads native instructions, skills, plugins and MCP servers,
accepts images and routes original permission requests, questions and MCP
elicitation to the editor. Approving a native action applies to that call.
Return to the originating file for pending questions. If the CLI asks for a dialog the
editor has no renderer for, the run stops with a diagnostic and the editor leaves it unanswered.
Native tools can affect files outside the design draft. A successful design
`finish` closes the Claude Code turn with a [PostToolUse hook](https://code.claude.com/docs/en/hooks)
after the tool result, without sending a follow-up prompt. An older CLI
without confirmed hook support must be updated for interactive design runs.
See [the project protocol](VENDORED.md#trusted-project-launches-2026-12-12).

### Project instructions and follow-ups

Project runs use the trusted folder and
[`--append-system-prompt-file`](https://code.claude.com/docs/en/cli-reference#system-prompt-flags).
Claude Code still discovers its own instructions. Its
[project instruction settings](https://code.claude.com/docs/en/memory#agents-md)
determine whether it reads `CLAUDE.md`, `AGENTS.md` or both. In an isolated
2.1.346 check, the default preferred `CLAUDE.md` when both existed and read
`AGENTS.md` alone when no project Claude file existed. The native
`claude-md-and-agents-md` option loaded both. vanGogh leaves that setting alone.
Setting `client_composed` on every prompt would also suppress the CLI's normal
file mentions, slash commands and some turn-start context. The same check
found that it suppressed the nested instructions attached to a file mention.

For an embedded run the server separates the text you typed from layer
names, project notes, earlier outcomes and other generated context. It
passes that context as a [plain-text document](https://platform.claude.com/docs/en/build-with-claude/citations)
so a quoted `@path` cannot silently attach the file to your request.
An intentional `@path` in your own message still uses native Claude Code
behavior. Offline checks with installed versions 2.1.341, 2.1.345 and
2.1.346 covered initial requests, image input and session continuation
against a simulated endpoint. The editor never retries a rejected context
document by submitting its contents as a typed prompt.

While Claude works, draft a follow-up in the composer. Send it after the
current run finishes, or stop that run first. The editor offers live steering
only for Codex. Claude Code's [streaming input](https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode)
can also [start another turn](https://code.claude.com/docs/en/cli-reference)
from queued messages. A replay acknowledgment alone cannot prove the current
turn consumed them.

With Claude Code 2.1.346 and a simulated model, a follow-up sent before a
design tool returned sometimes joined the current turn. Both user message
IDs appeared in its result. When a hook ended the turn, the same input
started a second model request after `finish`. Setting `shouldQuery: false`
prevented that request but the next `--resume` still included the queued
text. vanGogh keeps unsent text in the composer until you choose to send it.

## Standalone API quick start

With your own API key already available in `ANTHROPIC_API_KEY`, explicitly
enable metered use in the shell that launches the adapter.

```bash
uv sync
export CLAUDE_ADAPTER_PROVIDER=anthropic
uv run claude-adapter status
uv run claude-adapter serve        # http://127.0.0.1:8787
```

The following examples assume a loopback instance without an HTTP secret.
Both send billable requests.

```bash
curl -s http://127.0.0.1:8787/v1/messages -H 'content-type: application/json' -d '{
  "model": "claude-sonnet-5", "max_tokens": 500,
  "messages": [{"role": "user", "content": "Explain RAFT consensus in 3 sentences."}]}'
```

```python
import anthropic

client = anthropic.Anthropic(base_url="http://127.0.0.1:8787", api_key="unused")
msg = client.messages.create(
    model="claude-sonnet-5",
    max_tokens=2000,
    system="You are a careful research assistant.",
    output_config={"effort": "high"},
    messages=[{"role": "user", "content": "Trade-offs of LSM trees vs B-trees?"}],
)
```

### Example: logging a research batch

`examples/research_log.py` runs a file of prompts and writes one JSONL record per
prompt. Each record holds the full response, usage, stop reason, latency and the
adapter's headers: the session ID, plus anything emulated, ignored or warned about.

```bash
uv run python examples/research_log.py examples/prompts.example.txt \
    --out results.jsonl --model claude-sonnet-5 --effort high --delay 2
```

The prompts file has one prompt per line, or JSON lines such as
`{"id": "q1", "prompt": "…", "system": "…", "follow_up": "…"}`. A `follow_up` is
asked in the same conversation. The script limits unnecessary requests.

- Requests run one at a time.
- Rerunning the same command skips prompts already logged, so an interrupted
  batch picks up where it stopped.
- On a usage limit it stops and says when to resume.

You can continue any logged conversation later with
`x-claude-adapter-session: <session-id>`.

## Conversations and sessions

This section describes the standalone adapter. The editor's supervised process
does not expose transcript browsing, token counting or API documentation routes.

The Messages API is stateless: each request carries the whole conversation. The
CLI keeps conversations in sessions. The adapter connects the two like this:

- **New conversation** (one user message): a fresh CLI session.
- **Continuing a conversation the adapter produced:** send the history back as
  you received it, plus a new user turn, as with the real API. The adapter
  recognises the history from its own index and runs
  `claude --resume <session> --fork-session`. The CLI supplies the real earlier
  turns and prompt caching works (`cache_read_input_tokens` grows across turns).
  Forking means you can branch from any earlier point.
- **History the adapter didn't produce** (hand-written or edited turns) is
  rejected with a 400 that says so. The CLI has no public way to load arbitrary
  history, and the adapter won't fake it.
- **Continuing any Claude Code session**, including your own earlier CLI
  sessions: send the `x-claude-adapter-session: <session id>` header with only
  the new user turn in `messages`.
- Every response returns `x-claude-adapter-session-id`, the session that now
  holds the conversation.

```bash
curl -s http://127.0.0.1:8787/v1/adapter/sessions                  # conversations the adapter produced
curl -s 'http://127.0.0.1:8787/v1/adapter/sessions?scope=all'      # all Claude Code sessions (needs --extra sessions)
curl -s http://127.0.0.1:8787/v1/adapter/sessions/<id>/messages    # a session's turns, API-shaped
```

Listing uses the official Claude Agent SDK's `list_sessions()` /
`get_session_messages()`, installed with the optional `sessions` extra. The
adapter never parses the CLI's session files itself.

Sessions are kept by the CLI under its normal retention policy
(`cleanupPeriodDays`, 30 days by default). Each continued turn is a fork, so a
long conversation leaves one session file per turn.

## Tool use

Your tools reach the model through a small MCP server (`mcp_stub.py`), so the
model makes real `tool_use` calls. When it calls a tool, the adapter returns
`stop_reason: "tool_use"` while the CLI process **waits inside the tool call**.
Send your `tool_result` in the next request, as usual, and the same process
continues the turn. Nothing is replayed or reconstructed.

- Results must arrive within `CLAUDE_ADAPTER_TOOL_RESULT_TIMEOUT` (300 s by
  default), and to the same adapter process. Otherwise you get a 409.
- Parameters that change between the tool call and the tool result (model,
  system, …) can't be applied to the waiting process. You get a warning header.
- The Claude Code docs say an MCP call running over 2 minutes may be moved to
  the background. In `-p` mode, tests showed a 2.5-minute wait completing
  normally, but keep tool round-trips short to be safe.

## Tags, cancelling and disconnects

- **Correlation tag.** Send `x-claude-adapter-tag: <opaque>` (1–200 printable
  ASCII characters, otherwise a 400) to label a request, e.g. with your own run
  id. The adapter stores the tag with the sessions the request produces, lists it
  as `tag` in `GET /v1/adapter/sessions`, and echoes it in the
  `x-claude-adapter-tag` response header. A `tool_result` request without its own
  tag keeps the tag of the request that started the CLI process.
- **Cancel.** `POST /v1/adapter/cancel` with `{"tag": "…"}` and/or
  `{"session_id": "…"}` stops every matching request: queued ones are dropped
  without starting the CLI, and CLI processes are terminated whether they're
  generating or waiting inside a tool call. With both fields, both must match.
  `session_id` matches the session a process writes (`x-claude-adapter-session-id`)
  or the one it continues. The answer is `{"cancelled": <n>}`. A cancelled request
  ends with status 499 (`cancelled_error`), or an SSE `error` event if it was
  already streaming. Nothing is retried, and a session cut off before the CLI
  finished writing it isn't offered for continuation.
- **Client disconnects.** If the client goes away before its response is
  complete (while queued, before the first event, mid-stream, or during a
  non-streaming request), the adapter stops the CLI process the same way and
  cleans up after it. A process already waiting in a tool call has delivered its
  response, so it stays until its `tool_result`, the tool-result timeout, or a
  cancel.

## Web tools for one request

Standalone requests without the project header start with **no built-in tools** (`--tools ""`).
A request can turn on the CLI's own read-only web tools, and only those, with
`x-claude-adapter-builtin-tools: WebSearch,WebFetch` (either or both; any other name is
a 400). They are on for that request's CLI process only. The CLI runs them itself: a
search or fetch round stays inside one response, reported the way the Messages API
reports server tools — a `server_tool_use` block (`web_search` / `web_fetch`, with the
query or URL), then a `web_search_tool_result` (the results' titles and URLs) or
`web_fetch_tool_result` (the URL) — and `usage` sums the CLI's model calls. Send those
blocks back unchanged in the assistant turn when you continue. It can't be combined
with `output_config.format`.

```bash
curl -s http://127.0.0.1:8787/v1/messages -H 'x-claude-adapter-tag: my-run-42' -H 'content-type: application/json' -d '{…}'
curl -s http://127.0.0.1:8787/v1/adapter/cancel -H 'content-type: application/json' -d '{"tag": "my-run-42"}'
```

## Compatibility

### Native

| Feature | Notes |
|---|---|
| `model` | Full IDs (`claude-sonnet-5`, `claude-opus-5-5`, `claude-fable-5-1`, `claude-haiku-4-5-20251001`) or aliases (`opus`, `sonnet`, `haiku`, `fable`), within what your plan includes. |
| `system`, `max_tokens`, `stream` | Real token streaming with the model's own SSE events. |
| Multi-turn, prompt caching | See [Conversations and sessions](#conversations-and-sessions). |
| Images, PDFs | Base64 `image` / `document` blocks. |
| Client tools | Parallel calls, streamed `input_json_delta`, `is_error`, text and image tool results. |
| `thinking` | `disabled` (the default, as in the API) / `enabled` + `budget_tokens` / `adaptive`, via the documented `MAX_THINKING_TOKENS`. |
| `output_config.effort` | `low` … `max`, via the documented `--effort`. |
| `usage`, errors | As reported by the API. Errors have the API's shape and status codes, so SDK exceptions work. |

### Emulated (named in `x-claude-adapter-emulated`)

| Feature | How |
|---|---|
| `stop_sequences` | The adapter cuts the streamed text at the first match. `usage.output_tokens` at the cut is approximate. |
| `tool_choice` | Turned into an instruction in the system prompt and a `<system-reminder>` in the new turn. It worked reliably in tests but isn't enforced. |
| `output_config.format` (JSON schema) | The CLI's documented `--json-schema`, which is validated. Returned as one JSON text block, not token-streamed. |
| Text starting with `/` | Standalone requests escape it with a space. Native projects preserve Claude Code skill commands. |
| Text alongside `tool_result` | Delivered inside the last tool result, because MCP only carries tool results. |

### Ignored (named in `x-claude-adapter-ignored`; `CLAUDE_ADAPTER_STRICT=1` rejects them instead)

`temperature`, `top_p`, `top_k`, `metadata`, `service_tier`, `container`,
`context_management`, `cache_control`, and any unknown parameter.

### Not supported (400)

History the adapter didn't produce, assistant prefill, server tools
(`web_search`, `code_execution`, …), `mcp_servers`, Files API `file_id`
sources, and the Batches API.

## Response headers

| Header | Meaning |
|---|---|
| `x-claude-adapter-session-id` | CLI session holding this conversation. |
| `x-claude-adapter-emulated` | Features the adapter emulated for this request. |
| `x-claude-adapter-ignored` | Parameters that had no effect. |
| `x-claude-adapter-tag` | Echo of the request's correlation tag, when it sent one. |
| `x-claude-adapter-usage` | Active CLI usage windows on `/v1/` responses, such as `five_hour=0.42;seven_day=0.18` (utilization 0–1). Omitted until reported. Windows expire at the CLI's reset time or after five hours when undated. |
| `x-claude-adapter-warning` | Anything else you should know, e.g. `undocumented-cli-flag:--thinking-display`, `usage-five_hour-85pct`, `usage-limit-approaching-seven_day` (the CLI says the account is approaching that limit; bare `usage-limit-approaching` when it names none), `previous-turn-diverged` (the previous reply ended at `max_tokens` or an emulated stop sequence, so the CLI's copy of it differs slightly from yours), `thinking-may-not-disable-on-this-model`, `foreign-session-system-prompt-replaced`, `params-changed-during-tool-call-ignored`. |

## Documented and undocumented CLI behaviour

The adapter uses documented CLI features wherever they exist: `-p`,
`--output-format`/`--input-format stream-json`, `--include-partial-messages`,
`--resume`, `--fork-session`, `--model`, `--effort`, `--system-prompt`,
`--json-schema`, `--mcp-config`, `--allowedTools`, `--disable-slash-commands`,
and `MAX_THINKING_TOKENS`. A few further flags appear in `claude --help` but not
on the docs pages: `--tools`, `--setting-sources`, `--strict-mcp-config`,
`--system-prompt-snapshot`.

These pieces are undocumented. Each is reported rather than hidden:

| Used for | Undocumented piece | When |
|---|---|---|
| `thinking.display` | `--thinking-display` flag | Only if you request it; flagged per response. Disable with `CLAUDE_ADAPTER_ALLOW_UNDOCUMENTED=0`. |
| `max_tokens` | `CLAUDE_CODE_MAX_OUTPUT_TOKENS` | Every request. Named in the CLI's own error messages. |
| Matching tool calls | MCP `_meta["claudecode/toolUseId"]` | Tool calls. Falls back to matching name + arguments. |

Offline checks exercise **Claude Code 2.1.346** on Linux against a local
simulated model endpoint. They cover the installed CLI protocol and do
not establish provider access. `GET /v1/adapter/status` lists the CLI version,
model source, effort options and `finish_receipt` support.

## Differences from the real API

- **Fixed overhead.** The CLI always adds an identity line to the system prompt
  and short context reminders to the first turn: working directory/OS, model,
  date, account email and token budget. That's about 450–1,200 tokens, and it's
  included in `usage` and `count_tokens`.
- **`count_tokens` is measured, not computed.** It starts a real request, reads
  the input usage and stops, so it uses a metered generation.
- **Latency.** Each request starts a CLI process, which adds about 1–2 s.
- **Thinking.** Newer models think adaptively, so they may skip thinking on easy
  prompts. `MAX_THINKING_TOKENS=0` can't disable thinking on Opus 5.5 or Fable,
  per the Claude Code docs.
- **Research caveat.** You can't set `temperature`, and the CLI adds its own
  context, so results aren't comparable with bare API runs. Use it for
  exploration and pilots; for quantitative, publishable experiments, use the
  real API.

## Endpoints

The editor authenticates private requests with a separate per-launch key. Model discovery,
status, native decisions and cancellation are shared with standalone clients. The following
operations depend on the launch mode.

| Method | Path | |
|---|---|---|
| POST | `/v1/adapter/turn` | Personal editor only. Stream or return one project turn. |
| POST | `/v1/adapter/login` | Personal editor only. Start or cancel the installed CLI's sign-in. |
| GET | `/v1/adapter/session` | Supervised bridge only. Check binding from authenticated session and project headers. |
| POST | `/v1/messages` | Metered standalone or supervised API and cloud accounts. |
| POST | `/v1/messages/count_tokens` | Standalone only. Starts a metered request. |
| GET | `/v1/models`, `/v1/models/{id}` | CLI initialization models and effort levels. Resolved model IDs and token limits are included when reported. |
| GET, POST | `/v1/adapter/requests` | List or answer a pending decision using the authenticated run tag |
| GET | `/v1/adapter/sessions?scope=adapter\|all` | Standalone only. Sessions. |
| GET | `/v1/adapter/sessions/{id}/messages` | Standalone only. A session's turns. |
| POST | `/v1/adapter/cancel` | Stop requests and waiting tool calls by `tag` and/or `session_id` (see [Tags, cancelling and disconnects](#tags-cancelling-and-disconnects)) |
| GET | `/v1/adapter/status` | CLI version, auth, model choices and efforts, usage and guard state, requests in flight, capabilities |
| GET | `/health` | |

`model_source` distinguishes Claude Code discovery from operator configuration.
`model_resolutions` maps choices to IDs confirmed by the installed CLI during
initialization. An operator's native alias pin is included when the catalog
confirms its target. Conflicting alias reports leave the full ID's effort
levels unknown. A project can supply its own settings. Initialization does
not submit a prompt or verify model access.

`usage.windows` gives the latest utilization per active window. `usage.resets`
gives known reset times in Unix seconds under the same names. `usage.limit_warning`
identifies a named limit the CLI says is approaching. `usage.blocked` reports
an active CLI rejection. A full meter alone cannot block a run. vanGogh-managed bridges
keep these reports in memory for one process. Per-run token counts are separate.
Standalone bridges save the reports in `<data dir>/usage.json` for the selected
provider. Use a separate data directory for each account, since the adapter
does not store account identities.

When the personal CLI supports detached usage queries, the bridge checks plan limits in
the background with `get_usage` and `skip_behaviors`. This never submits a model prompt.
The normal refresh interval is at least two minutes. **Check again** requests a fresh check.
`usage.pending` marks a check in progress. If the CLI reports the credit setting,
`usage.extra_usage_enabled` reflects it. A missing value leaves the setting unknown.

## Configuration

| Variable | Default | |
|---|---|---|
| `CLAUDE_ADAPTER_PROVIDER` | unset | the editor selects personal access by default. Standalone clients must choose a metered provider. |
| `CLAUDE_ADAPTER_PORT` / `_HOST` | `8787` / `127.0.0.1` | also `serve --port/--host` |
| `CLAUDE_ADAPTER_MAX_CONCURRENCY` | `2` | CLI processes generating at once |
| `CLAUDE_ADAPTER_TOOL_RESULT_TIMEOUT` | `300` | seconds a tool call waits for your `tool_result` |
| `CLAUDE_ADAPTER_MAX_WAITING_TOOL_CALLS` | `8` | processes kept waiting on tool calls; the oldest is stopped beyond this |
| `CLAUDE_ADAPTER_REQUEST_TIMEOUT` | `0` | seconds per response; `0` disables the timer |
| `CLAUDE_ADAPTER_ALLOW_OVERAGE` | `0` | keep sending requests during paid extra usage. Ignored for personal editor runs. |
| `CLAUDE_ADAPTER_USAGE_WARNING` | `0.8` | usage fraction that triggers a warning header |
| `CLAUDE_ADAPTER_ALLOW_UNDOCUMENTED` | `1` | allow opt-in features that need undocumented CLI flags |
| `CLAUDE_ADAPTER_STRICT` | `0` | return 400 on parameters that would be ignored |
| `CLAUDE_ADAPTER_API_KEY` | unset | require this as `x-api-key` / Bearer |
| `CLAUDE_ADAPTER_CLAUDE_BIN` | automatic discovery | absolute executable path to pin, outside the project |
| `CLAUDE_ADAPTER_DATA_DIR` | `$XDG_DATA_HOME/claude-adapter` or `~/.local/share/claude-adapter` | CLI working directory and session index |
| `CLAUDE_ADAPTER_MCP_ENV` | unset | comma-separated names of additional custom environment variables for trusted project runs only |
| `CLAUDE_ADAPTER_MODELS` | CLI discovery | `id[=Display name],…` to override the model list |

The adapter searches absolute directories on its inherited `PATH`. On macOS
and Linux it then checks the [native installer launcher](https://code.claude.com/docs/en/setup)
at `~/.local/bin/claude` when `HOME` is absolute. If Claude Code is moved,
use **Check again** to refresh its version and model catalog.
When the executable changes during authorization, start a new run after
refreshing. An explicit path remains pinned until you reconfigure the bridge.

## Tests

```bash
uv run pytest                                          # offline: a fake `claude` (a real MCP client), no quota
uv run claude-adapter serve &
uv run python examples/smoke.py claude-sonnet-5        # live: ~20 metered requests
```

## Contributing

Contributions are welcome, from first-time bug reports to larger changes.
[Open an issue](https://github.com/dwivedi-ai/claude-adapter/issues) or send a
pull request. Some especially helpful things:

- **Breakage after a Claude Code update.** Include your `claude --version` and
  the output of `examples/smoke.py`. The adapter depends on CLI behaviour that
  can change, so these reports matter most.
- **Compatibility gaps.** Tell us about an SDK, framework or tool that sends
  something the adapter rejects or handles differently from the real API.
- **Testing on other platforms.** Only Linux is verified so far; macOS reports
  are welcome.
- **Docs.** Anything unclear, missing or wrong in this README.
- **Code.** Please add or update offline tests (`uv run pytest`, no quota
  needed) with your change. Keep the account-safety defaults intact: no
  retries, no token handling, nothing written into `~/.claude`.

If you're not sure whether an idea fits, open an issue to discuss it first.
