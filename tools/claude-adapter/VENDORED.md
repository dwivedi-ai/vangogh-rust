# Vendored claude-adapter

This vendored **claude-adapter** runs the installed Claude Code CLI for one local designer.
Standalone Messages access requires an explicitly selected API or cloud provider.

| | |
|---|---|
| Upstream | [github.com/dwivedi-ai/claude-adapter](https://github.com/dwivedi-ai/claude-adapter) |
| Upstream commit | `89f274c` (89f274cfb9571ac5fb0c46dc2062d5ef7d628af4, 2026-09-25) |
| Vendored on | 2026-10-08 |
| Local version | `0.1.0+vangogh.4` (upstream `0.1.0`) |
| Copied | `src/`, `tests/`, `examples/`, `pyproject.toml`, `uv.lock`, `README.md`, `LICENSE` |

## Why it's vendored

vanGogh needs a few adapter features that upstream doesn't have yet (docs/17 § "Changes to make in
claude-adapter", A1–A3). The user asked for a local copy in this repo, changed here, so vanGogh and
the adapter evolve and are tested together. The user's own checkout
(`~/Documents/projects/claude-adapter`) is never modified. Choosing Claude in `pnpm dev:server` starts this copy.

Preserve the private local project transport when updating upstream. The supervisor's
personal CLI launch disables the generic Messages endpoint. It cannot accept another
user's prompts or manage Claude.ai credentials. See the
[setup instructions](README.md#credentials-and-billing) and
[Anthropic credential guidance](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use).

## Local changes

1. **A1 — correlation tag.** Request header `x-claude-adapter-tag` (opaque, 1–200 printable ASCII
   characters, otherwise 400). It's stored in the session index entry (`Entry.tag`) for sessions
   the request produces, returned as `tag` in `GET /v1/adapter/sessions` (both scopes), and
   echoed in the `x-claude-adapter-tag` response header. A `tool_result` request without a tag
   inherits the tag of the request that started the CLI process. vanGogh sends
   `vangogh-run:<runId>`.
2. **A2 — cancel.** `POST /v1/adapter/cancel {"tag"?, "session_id"?}` (at least one; both must
   match when both are given) stops matching requests: queued ones are dropped without starting
   the CLI, and CLI processes are terminated whether generating or waiting inside a tool call
   (their waiting state is cleared). It returns `{"cancelled": n}`. Cancelled requests end with
   status 499 / `cancelled_error` (an SSE `error` event once streaming). The runner tracks
   requests in flight (`ClaudeRunner.turns`, `requests_in_flight` in `/v1/adapter/status`).
   - **Client disconnects (found and fixed).** Before this change, a streaming client that
     disconnected mid-response got its CLI process SIGTERMed, but the cleanup after it was cut
     short by the server's cancellation (the temp dir with the MCP socket was left behind, the
     reader tasks weren't cancelled, there was no SIGKILL fallback). A **non-streaming** client
     that disconnected left its CLI process generating to the end (using quota, and possibly then
     parked in a tool call for 300 s), as did any client that disconnected while its request
     was queued or before the first event. Now every `/v1/messages` request has a disconnect
     watcher from the start, and `CliProcess.close()` is idempotent and runs to completion even
     when its caller is cancelled (one shielded cleanup task).
3. **A3 — usage header.** `x-claude-adapter-usage: five_hour=0.42;seven_day=0.18` on every `/v1/`
   response, from the latest `unifiedWindows` the CLI reported in its `rate_limit_event`s
   (utilization 0–1, 2 decimals). It's omitted until a window has been reported, and windows
   whose `resetsAt` has passed are left out. The guard now observes rate-limit events as soon as
   they're read (before the response headers go out), and `/v1/adapter/status` lists
   `usage.windows`.
4. Version `0.1.0+vangogh.1` (`pyproject.toml`, `__init__.py`, `uv.lock`). A note at the top of
   `README.md`, plus docs for all of the above (README § "Tags, cancelling and disconnects",
   Response headers, Endpoints).
5. Tests: `tests/test_cancel.py` (new; real uvicorn server in a thread, because TestClient
   buffers whole responses), tag and usage tests in `tests/test_server.py`, and a `slow`
   scenario in `tests/fake_claude.py`. 60 → 82 offline tests.
6. **Invalid tool-input JSON doesn't kill the reply** (found in vanGogh's live eval, 2026-10-08).
   Claude Code streams tool input with fine-grained streaming, so a tool call's JSON can be
   invalid; `MessageAccumulator` raised on it mid-stream, the SSE response broke off, and the
   client's next request on that connection failed too. Now the input is kept as
   `{"INVALID_JSON": raw}` (the Messages API's convention) with a warning in the log, and the
   reply completes; vanGogh answers such a call with an error and the model calls again.
   `tests/test_events.py::test_invalid_tool_input_json_is_kept_not_fatal`; 83 offline tests.
7. **`vangogh_design` scenario** in `tests/fake_claude.py`, for vanGogh's end-to-end test
   (`crates/vangogh-ai/tests/adapter_e2e.rs`): the stand-in CLI designs with vanGogh's own tools over MCP,
   including `get_snapshot`, whose PNG must reach it as MCP image content (P2.1.3).
8. **Tool names as the CLI lists them** (found in vanGogh's live eval, 2026-10-09). The CLI lists a
   client's tools as `mcp__client__<name>`, but the client's system prompt names them bare, so the
   model sometimes called `get_outline` or invented no-op names (`get_outline_placeholder_skip`);
   the CLI rejects those before the client sees them, and each counts as a failed call (6 of 27
   cases). When a request has tools, the system prompt now says how the names map (emulation
   `tool_names`), and the `tool_choice: tool` instruction names the listed tool. `test_translate.py`.
9. **Usage warnings name their limit; model limits as the CLI reports them** (vanGogh P2.2.4b,
   2026-10-09). The CLI's `rate_limit_event` with `status: "allowed_warning"` names the limit
   (`rateLimitType`, e.g. `seven_day`, with `utilization` and `resetsAt`), but the warning was a
   bare `usage-limit-approaching`, so vanGogh showed an alarming "usage-limit-approaching" while the
   windows read 3 % / 27 %. Now it's `usage-limit-approaching-<rateLimitType>` (bare only when the CLI
   names none), and `/v1/adapter/status` has `usage.limit_warning` `{rate_limit_type, utilization,
   resets_at}` (null without a named limit, or once it has reset). The CLI's `result` line reports
   each model's `contextWindow` / `maxOutputTokens` in `modelUsage`; the adapter keeps the latest
   per model (and its `canonicalModel`) in `<data dir>/models.json` (`model_limits.py`) and lists them
   in `/v1/models` and `/v1/models/{id}` as `max_input_tokens` / `max_tokens`, the Anthropic Models
   API's names (a model the CLI reported on is found by id even if it's not in the static list).
   Tests in `test_server.py`; `fake_claude.py` reports `modelUsage` from `model_usage.json`. 88
   offline tests.
10. **The last usage report survives a restart** (vanGogh P2.2.4b, 2026-10-09). `UsageGuard` learned
   the usage windows only from the CLI's rate-limit events during requests and kept them in memory,
   so after a restart `/v1/adapter/status` had `usage.windows: {}` until the next request (vanGogh's
   Settings ▸ AI showed nothing). It now keeps the windows (utilization, `resetsAt`, when observed)
   and the named limit warning in `<data dir>/usage.json` (atomic write, like `models.json`), loads
   them on start, and drops what has reset since (without a `resetsAt`: after 5 hours). Nothing is
   invented: only what the CLI reported. Refusals (`check`) and warning headers still follow live
   reports only. `test_usage_store.py`; 94 offline tests.

11. **`vangogh_design` follows vanGogh's smaller tool list** (vanGogh S4.1, 2026-10-15). vanGogh now lists a
   core set of tools plus `find_commands` / `run_command` instead of every command, and a write's
   result ends with a check (`created 7:1` is followed by the layer's outline). The fake CLI's
   `vangogh_design` scenario creates its screen through `run_command`, asserts that `frame_create` is
   not listed, and reads the created id up to the first whitespace. Its comment now says that vanGogh
   sends the closing request after its run ends at `finish`. Test-only; the adapter itself is
   unchanged. 94 offline tests.

12. **Web tools for one request** (vanGogh S4.6c research mode, 2026-10-15; `0.1.0+vangogh.2`). The CLI
   still starts with no built-in tools (`--tools ""`) unless a request sends
   `x-claude-adapter-builtin-tools: WebSearch,WebFetch` (a subset; anything else is a 400). Then that
   request's CLI process gets `--tools` with those names and `--allowedTools` with them (plus
   `mcp__client` for client tools); nothing else changes, and every other request's sandbox is as
   before. vanGogh sends the header only for research runs. The CLI runs the web tools itself, so a
   web round no longer ends the response: `StreamTranslator` reports the built-in `tool_use` as a
   `server_tool_use` block (`web_search` / `web_fetch`), adds a `web_search_tool_result` (titles and
   URLs parsed from the CLI's `Links:` line) or `web_fetch_tool_result` (the URL) when the CLI's
   result line arrives, continues with the CLI's next model call in the same response (block
   indexes continue), and reports the summed usage. A web use in the same message as a client tool
   call ends that response with the client call (the CLI reports both results together only after
   the client's result), so its result block opens the process's next response (the pending uses
   live on `CliProcess.builtin_pending`; found in vanGogh's first live research run). Assistant history
   may carry those block types.
   It can't be combined with `output_config.format`. Tests: `test_builtin_web_tools_only_on_request`,
   `test_a_web_round_stays_inside_one_response`, `test_a_web_round_streams_with_consistent_indexes`,
   `test_a_web_use_beside_a_client_tool_reports_its_result_in_the_next_response` and the
   `web_research` and `web_beside_tool` scenarios in `tests/fake_claude.py`; 98 offline tests.

13. **Each picture is sent once** (2026-12-20; `0.1.0+vangogh.4`). A request repeats the whole
   conversation, and a design run looks at its canvas often, so a long run reached the 64 MiB request
   limit (413) on pictures alone, with the adapter at 940 MB. The CLI keeps the pictures it was given,
   so the fingerprint of a conversation now leaves out images inside tool results, and a client may
   omit them from earlier turns. The same 64 MiB of pictures then peak at 122 MB. An image a person
   attached still counts. `test_tool_pictures_identify_nothing`, `test_a_picture_is_sent_once` and the
   `two_tools` scenario.

14. **A thinking model is not a broken connection** (2026-12-20; `0.1.0+vangogh.4`). The adapter
   dropped the API's keepalives, so while the model thought the response was silent, and vanGogh gives
   a silent connection up after 180 s. It sent its own `ping` events only while it waited for a person
   or a background agent. Now the client hears one after every 15 s without an event, as long as the
   CLI's process lives. `test_a_silent_cli_is_not_a_broken_connection` and the `silent` scenario.

15. **One plan, two names** (2026-12-20; `0.1.0+vangogh.4`). The CLI calls the largest Max plan `max`
   in `auth status` and `Claude Ultra` when a session starts, so every run on it was refused as a
   different sign-in. Plans are now compared, not labels. Pro against Max, team plans, API keys and
   other tokens are still refused. `test_one_plan_may_have_two_names_but_two_plans_never_match` and
   `test_plan_usage_is_read_under_either_name_of_the_same_plan`.

## Working on it

```bash
cd tools/claude-adapter
uv sync --group dev
uv run pytest                     # offline, fake `claude`, no quota
uv run claude-adapter serve       # http://127.0.0.1:8787
```

## Updating from upstream

1. In a scratch directory, export the new upstream commit (exclude `.git`, `.venv`, caches and
   anything that isn't part of the project, such as `space-cd/`):
   `git -C ~/Documents/projects/claude-adapter archive <commit> src tests examples pyproject.toml uv.lock README.md LICENSE | tar -x -C <scratch>`
2. Diff it against the previous upstream commit (`89f274c`) and apply that diff here, keeping the
   local changes above. If upstream has adopted any of them, prefer upstream's version and drop
   the local one (update vanGogh's provider if names differ).
3. `uv sync --group dev && uv run pytest`, then the vanGogh side: `cargo test -p vangogh-ai -p vangogh-server`.
4. Update the commit, date and local version (`+vangogh.N`) in this file.

If these changes go upstream, send them as a PR to dwivedi-ai/claude-adapter from the user's own
checkout. That is the user's call; nothing here pushes anywhere.

## vanGogh run duration (2026-11-04)

The response timeout defaults to 0 (disabled), and the runner passes `None` to
`asyncio.timeout` in that case. Explicit positive timeouts still work. vanGogh owns run
cancellation and automatically continues responses that reach the provider's output ceiling.

## Trusted project launches (2026-12-12)

The authenticated local vanGogh sidecar accepts a base64 UTF-8 absolute path in
`x-claude-adapter-project`. Claude Code's print mode skips workspace trust prompts.
Before running in the directory, check the exact canonical folder against the
personal Claude Code configuration's `projects[path].hasTrustDialogAccepted`.
The personal file must resolve outside the project and its path must be
absolute. This read-only check depends on the CLI's configuration format.
If absent or unrecognized, an interactive run sends `claude/projectTrust`
to the editor and waits for explicit, one-process consent. Decline, timeout,
directory replacement or cancellation stops the launch before project hooks
can run. A noninteractive request must already have native trust. Session lookup
includes the project directory. A tool result must match the original run,
project and conversation. Native session IDs can only resume in their project.

Trusted launches append vanGogh's instructions to Claude's own prompt, preserve
settings and MCP discovery, and grant only the exact injected design tool names.
An actual call on the private MCP socket is required before dispatch. A streamed
tool proposal alone cannot mutate a draft. Delegate tools can participate in
the same draft and only the parent can finish it. The adapter waits through
background Agent notifications and keeps child messages out of the parent's stream.
The project web setting controls WebSearch and WebFetch. It does not isolate the
network. Other CLI tools execute inside Claude Code. Native result events pass
the tool name and success over SSE without the argument or result payload.

For trusted streaming requests with a run tag and
`x-claude-adapter-interactive: 1`, the adapter keeps stdin open with
`--permission-prompt-tool stdio`. Authenticated GET and POST calls to
`/v1/adapter/requests` use the same tag. Claude Code's `can_use_tool` prompts
support one-time permission decisions on the original input and answers to
`AskUserQuestion`. Only the approval dialog receives the full operation.
Pending prompts live in memory. A reply consumes its random identifier, and
withdrawal or cancellation invalidates it. Explicit CLI permission rules
continue to apply. No persistent permission changes are sent.

MCP form and URL elicitation use `mcpServer/elicitation/request`. Other control
subtypes fail closed with a native failure event. Pending requests are bounded
by count and aggregate bytes. The managed Unix adapter watches its parent's
stdin pipe for closure, including while waiting for a callback or MCP result.

For interactive project runs with a design finish tool, the bridge uses the
[Agent SDK hook protocol](https://code.claude.com/docs/en/agent-sdk/hooks).
An initialize handshake confirms hook registration before submitting the
prompt. A narrowly matched PreToolUse callback observes the operation without
granting permission. Only an accepted host result triggers a PostToolUse
response of `{"continue":false,"stopReason":"vanGogh design completed."}`.
The adapter waits for the native tool receipt and final successful session
result before sending the empty, zero-output-token closing message. Rejected
finishes can be corrected in the same run. This avoids extra model generations
and preserves the successful result on resume.

Tests cover both a simulated CLI and the installed Linux CLI 2.1.346 using
isolated homes and simulated model replies. Live provider access, cloud
accounts and third-party credentials require separate verification.

### Child process credentials

The common environment allowlist in `config.py` retains `CLAUDE_CONFIG_DIR`,
the user's home, paths, network proxy and certificate settings. The adapter
key, vanGogh server keys and OAuth environment tokens are excluded. Each
generation and its preflight probe receive the same provider-specific subset
from `auth.py`. Only output and thinking limits can be overridden by requests.
The adapter does not persist keys, login tokens or raw CLI authentication
responses.

GET `/v1/adapter/status` reports `auth.programmatic` and `auth.loggedIn`
as true for a confirmed personal CLI in private mode or the configured metered source.
The normalized status is cached for ten seconds for display. Each new
generation process, including token counting, requires a fresh successful
probe in its own directory. A tool result continues its existing process.
Unsupported credentials return HTTP 403 before generation.

The diagnostic probe uses `--bare` and the SDK's initialize message to
discover models, reported effort options and hook support without opening
the project or submitting a user message. Configured overrides remain
available when the CLI cannot list a provider-specific model. Only safe
diagnostic fields are returned, never account details. A corrupted local
session index blocks new runs and is left intact for recovery. Atomic writes
retain the previous file on failure and remove temporary files.

Automatic executable discovery filters out relative search paths. The
adapter checks the resolved executable's path, device, inode and change time
around authentication and before spawning a new generation. A replacement
requires a fresh probe. An already running CLI continues to own its turn.

The standalone usage cache described in item 10 now filters by provider
and skips older reports without that tag. Managed bridges ignore that file
and hold limit reports only for the current process. This keeps a new
billing configuration from inheriting the previous account's usage. The
status API includes active windows, their reported reset times, and model
alias resolutions from initialization.

Discovery and project runs inherit `ANTHROPIC_MODEL`, `ANTHROPIC_DEFAULT_MODEL`, the CLI's documented
alias overrides for Opus, Sonnet, Haiku and Fable, plus `CLAUDE_CODE_SUBAGENT_MODEL`. They also
inherit `CLAUDE_CODE_EFFORT_LEVEL` unless a run has an explicit effort choice,
since this variable [takes precedence over the flag](https://code.claude.com/docs/en/model-config).

The CLI retains [subprocess scrubbing and script caps](https://code.claude.com/docs/en/env-vars).
After trust and authentication checks, project runs also inherit configured shell and audit
wrappers, selected restrictive switches and MCP timing preferences. For an MCP reference
such as `${DESIGN_SERVICE_URL}`, the launcher can opt in with
`CLAUDE_ADAPTER_MCP_ENV=DESIGN_SERVICE_URL`. Unlisted custom variables stay unavailable.
Never put secret values in this list. These variables reach the CLI process and can be
visible to its hooks and tools. Prefer the integration's own private configuration for credentials.
The allowlist does not sandbox file access. Project data cannot alter the allowlist.

Managed project index keys include a digest of the canonical Claude settings directory
and provider name. Unscoped legacy records are preserved but cannot prove a matching
profile. The supervised bridge checks ownership with authenticated `GET /v1/adapter/session`.
The project and session headers stay out of the URL. Only an explicit false answer permits
a fresh turn with portable context. A mismatch at submission returns `session_unavailable`
before launch. This does not identify the account or detect a new user in the same profile.
Use separate config directories for separate accounts. The adapter never reads account
identifiers to bind sessions.

### Managed session index

The supervised bridge uses Python's standard `sqlite3` module. Each fork retains
its own handle. Lookups match the profile, project and exchange without loading
prior turns. The index stores the opaque handle, digests and a flag indicating
whether the CLI kept a different ending. It omits prompt text, credentials,
model output, path strings and native transcripts. Each operation closes its
connection so replacement of the index takes effect before the next lookup.

The first import streams `sessions.json` into a private transaction. A malformed
record aborts the import before publication. Only scoped project records can
establish ownership. The standalone service keeps its original JSON file.
The empty `sessions.v1-imported` marker prevents another import after the database
is removed. Existing native CLI sessions and project data remain untouched.

For a damaged index, stop vanGogh, preserve the data directory and restore a
known good private copy. Alternatively set `CLAUDE_ADAPTER_DATA_DIR` to a fresh
private directory. Sessions without a matching local handle continue from
recent project outcomes on the next explicit Send.
