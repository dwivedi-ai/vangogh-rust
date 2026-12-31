<p align="center">
  <img src="apps/web/src/assets/app-icon.png" alt="" width="88" height="88">
</p>
<h1 align="center">vanGogh</h1>
<p align="center">
  <strong>A local-first design editor built with Rust, Skia and WebAssembly.</strong><br>
  Draw on an infinite canvas, build a design system and review edits from Claude or Codex.
</p>
<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#try-the-sample">Try the sample</a> ·
  <a href="#features">Features</a> ·
  <a href="#choosing-an-ai-provider">AI setup</a> ·
  <a href="ARCHITECTURE.md">Architecture</a>
</p>

![The vanGogh editor in dark mode with three illustrated travel screens, the Discover text layer selected and its typography controls open.](docs/assets/roam-canvas.png)

vanGogh runs in your browser and saves projects in local folders. You can design offline
without an account. If you connect an agent, you can give it a selection, preview its edits
and decide what to keep. [See what data goes to the provider](ARCHITECTURE.md).

## Try the sample

[Download Roam.vangogh](https://raw.githubusercontent.com/dwivedi-ai/vangogh-rust/main/examples/Roam.vangogh)
or use [the copy in this repository](examples/Roam.vangogh). Once [vanGogh is running](#quick-start),
open a project, choose **Import file** and select the file. The three screens, illustrations
and text are editable. Try selecting **Discover** on the Explore screen and changing its weight.

### Review a proposed edit

In this example, a scripted agent changes **View route** from teal to blue and reduces its
corner radius from 26 to 14. The Review panel also shows that the new fill would break the
link to the shared **Brand/Primary** color. Switch between **Before** and **After**, then
accept just the radius if you want to keep the original color.

![The light editor previews a blue View route button. Review lists the proposed fill, variable binding and corner radius alongside Reject and Accept.](docs/assets/roam-review.png)

### Explore the color system

Click an empty part of the canvas and open **Local variables**. Roam has 11 colors across
three modes. Change **Brand/Primary** in the Alpine column to see the active filter and
the route button update together.

![Local variables in Roam with Alpine, Sunset and Twilight columns and the Twilight accent color picker open.](docs/assets/roam-variables.png)

## Features

| Workflow | What you can do |
| --- | --- |
| Canvas and layers | Pan and zoom across an infinite canvas. Organize pages, sections, frames and groups. Align, distribute, snap, reorder, lock and hide layers. |
| Drawing and type | Edit vector paths, combine shapes with boolean operations, apply masks, gradients, image fills, strokes and effects, and adjust text styles and spacing. |
| Responsive layout | Build nested flex and grid layouts. Set padding, gaps, wrapping, constraints and fixed, fill or content-based sizing. |
| Design systems | Create reusable components, variants and instances. Override properties, bind variables, switch modes, share styles and update project libraries. |
| Agent sessions | Start a quick prompt on a selection or continue a project conversation. Attach images, give project guidance, save decisions and connect external agents through MCP. |
| Review and recovery | Switch between Before and After, inspect property changes, keep newer edits, and hold to confirm destructive proposals. Undo a batch, inspect versions or restore a screen. |
| Project assets | Track originals, revisions, credits and licenses. Locate uses of an image and preview a replacement before updating a fill. |
| Feedback and checks | Pin comments to the canvas, inspect design lint findings and review what an agent verified. |
| Export and tooling | Export PNG, PDF or a portable design. Generate HTML and CSS, Tailwind, React, SwiftUI or Compose from the codegen library. Exchange design tokens in DTCG format. |
| Automation | Create and inspect designs from the CLI, run command scripts, or use the local server and MCP tools to stage edits for review. |
| Workspace | Choose a local project folder, recover disconnected storage, restore backups, customize the toolbar and switch between themes and densities. |

## Quick start

### Get the source

```bash
git clone https://github.com/dwivedi-ai/vangogh-rust.git
cd vangogh-rust
```

### Build and run

Requirements include Rust 1.94, Python 3.9+ for architecture checks, Node 22, pnpm (the version in `package.json`), wasm-pack,
and Emscripten 6.0.11. Native Rust builds link Skia against FreeType and Fontconfig on Linux.
Install `freetype-devel fontconfig-devel` on Fedora or `libfreetype-dev libfontconfig-dev` on Ubuntu.
The browser engine requires the `wasm32-unknown-emscripten` Rust target; layout requires
`wasm32-unknown-unknown` (install both with `rustup target add`). Install the Emscripten
SDK at `~/emsdk`, or set `EMSDK` to its location; the build script loads `emsdk_env.sh`.
The [agent setup](#choosing-an-ai-provider) uses each installed CLI and its existing sign-in.
The source Claude Code bridge uses [uv](https://docs.astral.sh/uv/) and
Python 3.12 or later with the standard `sqlite3` module.

```bash
rustup target add wasm32-unknown-emscripten wasm32-unknown-unknown
cargo install wasm-pack --locked
pnpm install --frozen-lockfile
pnpm start
```

Open [the local editor](http://127.0.0.1:7410) in a current desktop Chrome with WebGL 2.
`pnpm start` builds the browser engines and editor as needed, then runs one local server for
the editor and API. It uses your saved workspace. To try a separate existing folder on another
port, use `pnpm start --workspace /absolute/path/to/folder --port 7411`.
Both agent checks run in the background. The server manages their processes.
Keep it running while editing. Stop it with Ctrl+C.

For frontend development with live reload, build the engines once using `pnpm build:layout`
and `pnpm build:wasm`. Run `pnpm dev:server` and `pnpm dev:web` together, then open
[the development editor](http://localhost:5173). The development server uses `.dev-workspace`
unless you select a workspace explicitly.

### Local release build

Use `pnpm build:release` after installing the prerequisites and dependencies above, plus
`uv`, `curl`, `zstd`, `shasum` and standard native build tools. The script
builds both browser engines, checks the production size budgets and creates a native archive
and SHA-256 checksum in `target/release`. On Linux, extract into a fresh directory, run
`./vangogh-server` there and open [the editor](http://127.0.0.1:7410). The editor and API
share one loopback port. See [local setup, agents and rollback](docs/local-release.md).

Run `bash scripts/test-release.sh` from the source checkout to verify the archive against
disposable projects. Set `CHROMIUM_PATH` if needed. Add `--installed` on Linux with Node 22,
unprivileged network namespaces, Codex and Claude Code installed for a loopback-only agent
check. Tests use simulated model replies. The release build can reuse already verified local
engine outputs with `bash scripts/build-release.sh --reuse-engines`.

### Standalone CLI

These commands work directly on design files. For the last example, set `SCREEN_ID`
to a frame ID shown by `tree` and use a separately configured
[metered Messages adapter](tools/claude-adapter/README.md#standalone-api-quick-start).
The browser editor manages its own connection.

```bash
cargo run -p vangogh-cli -- new demo.vangogh
cargo run -p vangogh-cli -- exec demo.vangogh frame.create '{"device":"phone","name":"Login"}'
cargo run -p vangogh-cli -- tree demo.vangogh
cargo run -p vangogh-cli -- ai demo.vangogh "Design a login screen" --scope "$SCREEN_ID"
```

## Repository

| Path | What |
|------|------|
| `crates/vangogh-schema`, `vangogh-doc`, `vangogh-commands` | Document model, transactions/undo/drafts, the command API |
| `crates/vangogh-server` | Local server: project folders, live sync, AI runs |
| `crates/vangogh-ai` | Claude and Codex providers, design tools, agent loop |
| `crates/vangogh-cli` | `vangogh` command-line tool |
| `crates/vangogh-geometry`, `vangogh-io` | Geometry and path math; reading and writing project folders and `.vangogh` files |
| `crates/vangogh-render`, `vangogh-wasm` | Skia renderer (native PNG/PDF export, golden tests) and its WebAssembly build for the browser canvas |
| `crates/vangogh-layout`, `vangogh-layout-web` | Auto layout (flex + grid) and constraints; its browser build for live previews |
| `crates/vangogh-lint`, `vangogh-codegen`, `vangogh-tokens` | Design lint, code generation (HTML/Tailwind/React/SwiftUI/Compose), design tokens (W3C DTCG) |
| `crates/vangogh-mcp` | MCP server so external agents (Claude Code and others) can design in vanGogh inside tracked runs |
| `crates/vangogh-bench` | Runnable performance benchmarks (`--check`) |
| `packages/engine`, `packages/ui`, `apps/web` | TypeScript client, UI kit, React app |
| `tools/claude-adapter` | Vendored claude-adapter (Python; `uv run pytest` there) |

### Where to change behavior

The editor and other views depend on shared state, API clients and utilities. Keep
`src/api`, `src/state` and `src/lib` independent of `editor`, `components` and `pages`.
When two features need the same behavior, put that behavior in a module they both import.
For example, grid and flex previews share the tree builder in `editor/doc/layoutTree.ts`.
`pnpm typecheck` checks these boundaries and detects cycles in the web app's static
runtime imports. Type-only imports and lazy loading are excluded.

| Change | Owner | What to preserve |
| --- | --- | --- |
| Keyboard, pointer or inspector edits | `apps/web/src/editor/doc/commandSession.ts`, `undoGroups.ts` | A nested gesture joins its caller’s undo group. |
| Server data in React | `apps/web/src/api/queries/` | Share cache keys and retry policy in `cache.ts`. Keep optimistic changes and rollback together. |
| Design commands and markup | `crates/vangogh-commands/src/{edit,markup,variants}/` | Reuse the property and layout rules across entry points. |
| AI execution and review | `crates/vangogh-server/src/ai/` | `provider` manages connections, `worker` runs jobs, `completion` records results and `review` applies decisions. |
| Document writes | `crates/vangogh-server/src/docs/` | Append edits to the local log before publishing. Restore editing sessions separately from AI sessions. |
| Website import | `vangogh-server/src/lens/`, `vangogh-capture/src/build/` | Capture reports progress. The server places screens through document commands. |
| Export fidelity | `vangogh-layout`, `vangogh-tokens`, `vangogh-codegen` | Grid placement and platform names come from layout and tokens. Emitters consume those results. |

## Choosing an AI provider

Open **Settings → AI** to check each installed runtime, version, sign-in, reported limits and models.
Discovery can check account limits in the background without sending a prompt. Choose an
agent, model and supported effort in the composer. **Configured by Codex** and **Configured by
Claude Code** leave model selection to the CLI. A catalog default can differ from your settings.
You can change agents for the next request while another runs. Each run keeps its own
settings and attribution. Missing agents, account errors and interrupted sessions leave the editor
available for manual work. The default server listens on loopback at `http://127.0.0.1:7410`.

Discovery checks absolute directories on the server's `PATH`. If a desktop launch misses shell
settings, both agents also check `~/.local/bin` on macOS and Linux. Codex tries an absolute
[`CODEX_INSTALL_DIR`](https://learn.chatgpt.com/docs/config-file/environment-variables) after
`PATH` and before the standard installer location, which on Windows is
`%LOCALAPPDATA%\Programs\OpenAI\Codex\bin`. An explicit `CLAUDE_ADAPTER_CLAUDE_BIN` in the
managed bridge takes precedence and must point to the executable by absolute path.

- **Codex** uses the installed [app-server](https://learn.chatgpt.com/docs/app-server#auth-endpoints)
  over stdio. It can use an existing ChatGPT login in this local open-source app. When signed out,
  select **Sign in to Codex** and follow the link from the CLI. You can cancel in Settings.
  A separately billed Codex configuration requires explicit consent. Interactive consent covers
  the current native authentication type and provider ID. vanGogh rechecks both before
  sending a prompt. Codex [ignores project-level provider overrides](https://learn.chatgpt.com/docs/config-file/config-advanced)
  and owns its account limits and credit settings.
  vanGogh displays reported windows and spending warnings. It never redeems credits or switches
  to an API key when a limit is reached.
- **Claude Code** runs your installed `claude -p` with streaming JSON. For your own local
  use, the [managed bridge](tools/claude-adapter/README.md#credentials-and-billing) checks
  your existing personal sign-in, including Max. When signed out, select **Open Claude Code
  sign-in in your browser**. Claude Code handles the browser callback and credentials.
  Keep Fast mode off. vanGogh currently excludes Team and Enterprise sign-ins from this
  personal path. A failed local check can stop a request before Anthropic receives it.
  [Plan limits](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan)
  apply. **Enabled usage credits can incur charges.** To avoid overages, turn them off
  [in your account](https://support.claude.com/en/articles/12429409-manage-usage-credits-for-paid-claude-plans)
  before sending. Usage warnings may arrive after a charge.
  **Connect a metered account** offers separately billed Console keys, a native key helper,
  Amazon Bedrock, Google Cloud or Microsoft Foundry.

Interactive metered consent applies across tabs until disconnect or server restart. During a live task,
finish or stop that agent before changing its billing. Credentials never belong in a chat, project or
attachment. A temporary key passes to the local managed process in memory. On restart, explicit
launch settings such as `CLAUDE_ADAPTER_PROVIDER` apply again. Setting
`VANGOGH_ANTHROPIC_API_KEY` explicitly selects the separately billed direct Messages API
instead of the two native runtimes. It lacks Claude Code's native project tools.

Review the displayed folder before trusting a project. Agent instructions, integrations and hooks
in that folder can run with the CLI's permissions. Canvas selection limits design commands.
Native tools can also read files, run programs or use connected services. Return to the
originating file for pending native decisions. Check the receipt. Canvas review and Undo
cover design edits. Lens has separate Undo for tracked source changes. For other effects,
check the original service or disk. Independent CLI clients can also connect over
[standalone MCP](crates/vangogh-mcp/README.md).

Switching providers shares up to five recent outcomes, such as summaries and layer IDs.
Native handles and raw conversation history stay with their provider. After a project move
or missing local Claude handle, the next Send can start a new native session from those
outcomes. Check its warning. An uncertain launch or a CLI refusal requires your attention.
While Claude Code runs, draft a follow-up and send it after completion or Stop.

### Active Codex turns

Your own prompt can invoke native skills. A layer name such as `$my_skill` should remain data.
vanGogh sends the design brief, project context and any replayed history separately from your
prompt and image inputs. Since [Codex 0.135.0](https://github.com/openai/codex/blob/rust-v0.135.0/codex-rs/app-server-protocol/schema/json/v2/TurnStartParams.json),
the [experimental turn protocol](https://github.com/openai/codex/blob/rust-v0.177.1/codex-rs/app-server-protocol/src/protocol/v2/turn.rs)
supports untrusted context. vanGogh replaces it each turn, using ordered fragments up to 16 KiB
to avoid truncating long sections. Older or unidentified clients receive the same data as labelled
JSON with literal `$` and `@` escaped. Project instructions and native skill discovery stay with Codex.

You can send a text update while Codex works. Wait for confirmation and check the run before
resending an unconfirmed update. Updates use the active native turn and may cause another model
request. They keep its provider, permissions and canvas scope. Each update may contain up to
16 KiB of UTF-8 text, with 16 updates and 64 KiB total per turn.

Each Codex connection accepts native events up to 64 MiB. The paged model catalog, queued events
before acknowledgement, pending questions with their patches, and tracked file changes each have
a separate 64 MiB budget. At most 1,024 early events, 128 pending questions and 128 active file
changes may wait at once. Exceeding a budget produces an error and grants no permission. The
server displays up to 128 reported usage windows and caches context sizes for up to 512 models.
It times out stalled reads and writes after 180 seconds. A pending permission or input request
suspends the read timeout while the CLI is running. The configured run duration still applies.

### Verify installed clients offline

On Linux with Node 22, `unshare`, `ip`, enabled unprivileged user namespaces and both CLIs on PATH,
run `cargo build -p vangogh-server -p vangogh-mcp` and then `node scripts/test-installed-agents.mjs`.
This uses a disposable home, loopback-only network and local model fixtures. It checks Codex project
discovery, shell working directory, canvas staging, steering, explicit skill invocation and native model and effort defaults
on resume, plus Claude Code project discovery,
file reading, MCP discovery, approval and refusal, PNG feedback, restart and recovery. It requires no provider account.
For a focused Claude session check, pass `--claude-portability` for moving a project and losing
the index, or `--claude-index-replacement` for restoring an earlier index while the app runs.
The fixtures target the installed-client versions in the [verification record](docs/notes/2026-12-12-integration-verification.md).

## Project storage

Outside development, the server uses `--workspace`, then `VANGOGH_WORKSPACE`, then the path in
`~/.vangogh/workspace.json`. It keeps an existing `~/vanGogh` installation or starts a new one
at `~/vangogh-workspace`. If a configured drive is missing, the editor opens with recovery
controls. Reattach the original drive and choose **Reconnect**. vanGogh checks the folder
identity before resuming writes. In **Settings → Workspace**, changing the saved folder
takes effect on the next normal launch and leaves existing projects in place. **Link project
folder** opens an external project where it lives. Removing the link preserves that folder.
Storage totals exclude external projects and symbolic links. **Clear cache** removes
recognized local previews and log indexes that vanGogh can regenerate.

If the saved workspace setting is damaged, vanGogh opens Settings with no folder selected.
Choose **Change workspace**, save an existing folder, then restart. Before replacing an
invalid settings file, vanGogh preserves its contents in a private `workspace.corrupt-*.json`
beside the original. If it cannot preserve those bytes, the original stays in place.
Read-only projects still support image, PDF and design export and a backup to another drive.

If the edit journal changed outside vanGogh, keep the design open and save a separate local
copy. Restore the matching journal before selecting **Retry save**. This checks the journal
again without approving an overwrite. A changed design file has a separate **Resolve…** action.

Use Project → Assets to inspect originals, record a source and license, compare revisions,
and restore missing images. **Find layers** checks the selected revision against active files and links
to matching layers, including identical copies. **Saved references** shows where the same revision
appears in past versions, Trash, saved proposals, published libraries and project records. A text
mention counts too. Expand a group to see examples. A partial scan lists any groups it could
not finish. **Reveal in folder**
opens the location of a present original. A replacement starts with unknown terms. Placed images and
historical credits stay with the original bytes. In the image fill picker, choose
**Check for image updates** to preview a replacement and **Update this fill** to use it.
Undo restores the previous revision. Use Project settings for the brief and
decisions, or type `/remember` followed by a decision in the message box.

### Back up and restore a project

Finish active runs and resolve pending saves. In the project menu choose **Save backup…**
and select an existing folder outside your workspace and projects. vanGogh creates a new
folder with the designs, original assets, manifest and hidden project records. It verifies
the copy and reports any missing or damaged indexed image revisions. **Keep backups
private.** They include conversations, decisions, pending proposals and project history.
Use a design export when you only intend to share the design and its referenced images.

To restore, open a separate workspace and choose **Settings → Workspace → Restore project
backup**. Select the backup folder containing `vangogh.project.json` and the hidden
`.vangogh-backup.sha256` file. The editor verifies the copy, preserves the original IDs
and leaves the backup untouched. A workspace with conflicting project or file IDs cannot
accept the same copy. For an older manual backup, stop the server and copy the complete
project folder, including hidden `.vangogh/`, into an empty workspace before opening it.

For a storage smoke test, run
`cargo test -p vangogh-server --test integration -- workspace assets::`.
It uses temporary projects, simulates disconnection by moving a folder and verifies recovery
from a whole-project copy. Manual runs of the CI workflow add the `portable-storage` job
on macOS and Windows. Real removable drives and desktop file managers still need device testing.

Use the [implementation and verification record](docs/notes/2026-12-12-integration-verification.md)
for compatibility details and known limitations. The [earlier progress report](docs/notes/2026-12-12-astra-progress.md)
and original design specifications predate personal Claude Code support and workspace recovery.

## AI runs

A run has no limit on its time, steps, changes or pictures, whether the built-in AI or an agent connected over
MCP does it. It works until the agent is done, you stop it, or the agent is gone. Work it staged before then
waits for your review. The agent's own usage limits still apply, and a research run ends at the time its plan
was approved with. Up to eight connected agents can work on one file at once.

Claude requests up to 32,000 output tokens per response, including thinking; `--ai-max-tokens N` changes that.
Codex uses its own model output limits. The agent can continue a truncated response. `CLAUDE_ADAPTER_REQUEST_TIMEOUT`
sets a separate timer for adapter generation in seconds. Its default of zero leaves timing to the caller.

## Development

Pushes to `main` and pull requests check Rust editing, layout, geometry and draft behavior,
run the engine and web tests, type-check the frontend and build it. These checks exercise
features without a GPU, a signed-in agent or a target frame time. Use **Actions → CI → Run
workflow** for browser, adapter, cross-platform storage and packaging checks. The benchmark
job records measurements for comparison on comparable machines.

The server listens only on loopback. Run one server for each workspace. No database service
or vanGogh account is required. The local Claude bridge uses a private SQLite file for session lookup.

```bash
pnpm test:rust          # Rust library tests
pnpm test:web           # browser and engine unit tests
cargo test --workspace  # complete Rust suite, including integration binaries
pnpm typecheck
```

For a focused server check, run `cargo test -p vangogh-server --lib drafts::` or
`cargo test -p vangogh-server --test ai`. For a grouped suite, use a module filter such as
`cargo test -p vangogh-server --test integration comments::`. The full suite includes
browser tests. Local builds use two jobs and two Rust test threads by default.
For lower peak memory use
`RUST_TEST_THREADS=1 cargo test -j1 --workspace --lib`.
After the suite finishes, `python3 scripts/clean-test-binaries.py --dry-run` reports the space
used by debug test executables. Omit `--dry-run` to reclaim it. The next test run will relink
those executables. The development server and compiled dependencies stay in place.
Run the cleanup while Cargo is idle. It only covers this checkout's default `target/debug`.
Use `cargo clean --profile dev` for a full debug rebuild.

The CLI reference test builds the 20-screen example in a temporary directory and checks
its digest and rendered screens. To open it locally, run
`cargo run -p vangogh-cli -- script fixtures/ds/app-20.vangogh-script fixtures/ds/app-20.vangogh`.

With the web app and demo AI server running, use
`bash scripts/e2e-all.sh /tmp/vangogh-e2e --quick` for editor and AI smoke coverage.
Omit `--quick` for all eleven browser suites, or pass specific `e2e:*` scripts.
Set `VANGOGH_WEB_URL` to the web origin (default `http://localhost:5191`).
Set `VANGOGH_E2E_SCREENSHOTS=all` to include progress screenshots.
Run the GPU benchmark separately against the release server and production frontend.

To exercise a large agent review, build the debug server with `cargo build -p vangogh-server`
and both browser engines, then run `bash scripts/test-project-journeys.sh e2e:large-review`
with Chrome available via `CHROMIUM_PATH`. The test stages 1,800 new layers and one screen
deletion in a disposable project. It checks that the original stays intact before confirmation,
that one hold applies the entire proposal and that one undo restores the original.

## Repository use

Created and maintained by **Ankit Dwivedi**. vanGogh is a single-user application in active
development. [Back up important projects](#back-up-and-restore-a-project) before upgrading.

The product name is **vanGogh**. Packages, commands, environment variables, and file
extensions use conventional casing: `vangogh`, `VANGOGH_*`, and `.vangogh`.

Build output, dependencies, credentials, local workspaces, and AI session logs are
excluded from Git. The tracked `docs/` folder contains the architecture review and archived specifications.
Local research and agent instructions are ignored. Install dependencies and build the browser modules before running.

## Historical benchmarks

In an earlier comparison, the `development` editor opened a 10 MB design in **71% less time** than `main`. On a 100,000-rectangle canvas, its 99th-percentile zoom frame times dropped by **30–32%** across all three scales tested.

![A 10 MB design opened in 2.93 seconds on main and 0.86 seconds on development. At 100% zoom, 99th-percentile frame time fell from 29.1 to 20.4 ms. At 400% it fell from 26.4 to 18.0 ms, and at fit-to-page from 24.7 to 17.2 ms.](docs/assets/editor-benchmarks.png)

Compared production frontends from `main` (`c278e85`) and `development` (`8bba728`) in Chromium on Intel Iris Xe graphics, using the same release server binary. File-open times are the median of three navigations with the browser engine cached. [Benchmark data (CSV)](docs/assets/editor-benchmarks.csv)

Copyright © 2026 Ankit Dwivedi. Licensed under [Apache-2.0](LICENSE); see [NOTICE](NOTICE)
for attribution. Vendored dependencies and fonts retain their own included licenses.
