# vanGogh local edition

Check the archive against its SHA-256 checksum and extract it into a new folder. Keep the server, MCP connector, scripts and tools together. Start the application once from that folder.

```sh
./vangogh-server
```

Open [the local editor](http://127.0.0.1:7410) in a recent desktop Chrome with WebGL 2 enabled. The server serves the editor and API on loopback. If the port is occupied, pass `--port 7411` and open the same port in the browser. Use Ctrl+C to stop and wait for the process to exit before moving a project. No Node runtime, Python installation or web development server is needed to edit.

Linux archives need the matching processor architecture and compatible system libraries, including glibc, libstdc++, FreeType and Fontconfig. Check your glibc version with `getconf GNU_LIBC_VERSION`. The Fedora 45 x86-64 build requires glibc 2.44 or later. On an older distribution use an archive built for that distribution or build from source on the target system.

## Design from the command line

With Node 22 and an installed, signed-in Claude Code or Codex, one command makes a design and saves its picture.

```sh
node scripts/native-agent.mjs claude "Design a plant care app's home screen and save it as fern.png" --mcp ./vangogh-mcp --out "$HOME/Pictures"
```

`pnpm native-agent claude "…"` does the same. The agent has vanGogh's tools only and asks nothing. The design waits for your review in vanGogh. If vanGogh is closed, the command runs it without an editor until the task is done, on your usual workspace or on `--workspace FOLDER`. Another vanGogh can't open that workspace meanwhile. Run the command with `--help` for the other options.

## Protect existing projects

For an initial trial, create a new folder and pass its absolute path with `--workspace`. For example

```sh
mkdir -p "$HOME/vanGogh-trial"
./vangogh-server --workspace "$HOME/vanGogh-trial"
```

A workspace contains project folders. A project contains editable design files, original assets and hidden metadata. Without an override the server respects existing workspace settings and legacy installations. A new installation defaults to `~/vangogh-workspace`. Use only one server per workspace. Never point the trial at a live project managed by another server. If a saved volume is missing, reconnect it in Settings or choose another workspace.

Before upgrading, stop the old server and copy the entire workspace including hidden directories. Back up linked projects outside the workspace separately. Keep those copies unchanged. If rolling back, stop the new server and open a separate copy of the pre-upgrade backup with the old build. Older builds cannot interpret every proposal, receipt or conversation link. Exported design files alone are insufficient for recovery.

## Import a codebase

Lens needs Node 22 and a local Chromium browser. The package contains the capture driver and Playwright Core. To use an existing installation, start the server with `CHROMIUM_PATH=/usr/bin/google-chrome ./vangogh-server`, substituting your Chromium executable. Inspect the proposed startup command before allowing a project to run.

## Installed agents

Starting the server also starts discovery. HTTPS services require a working system
certificate store. Check **Settings → AI** for each CLI's availability,
sign-in, models and reported usage. Choose **Check again** after installing a missing CLI.
The archive includes the Claude bridge and its private Python runtime. Install each provider's
CLI separately. You can edit offline while discovery runs.

- **Codex** uses your installed [Codex app-server](https://developers.openai.com/codex/app-server/).
  When signed out, select **Sign in to Codex** and follow the OpenAI link.
- **Claude Code** runs in the background with your existing personal sign-in, including Max.
  When signed out, choose **Open Claude Code sign-in in your browser**. The CLI owns
  [authentication](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use).
  Keep Fast mode off. The personal path excludes Team and Enterprise accounts. Never paste
  a subscription token. To avoid charges beyond plan limits, disable
  [usage credits](https://support.claude.com/en/articles/12429409-manage-usage-credits-for-paid-claude-plans)
  in your account before sending.

**Connect a metered account** is optional. Approved API or cloud requests can incur charges
across tabs. A temporary Console key stays in memory until disconnect or server restart.
Restarting restores your launch settings. See `tools/claude-adapter/README.md` in the archive.

Choose an agent, model and effort in the composer. A configuration check cannot guarantee
access. Before trusting a project, review the folder whose instructions and hooks can run.
Answer permission requests in the originating file. Canvas Undo covers design edits. Lens
tracks its own source edits separately. Native shell commands and external services can
have other effects.

Switching agents affects the next Send. After a move or restore, a missing local Claude
session can continue from recent project outcomes. The private CLI index and sign-in stay
on the computer, outside the project backup.
