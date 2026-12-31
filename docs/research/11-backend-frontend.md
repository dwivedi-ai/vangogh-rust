# 11 — Backend and frontend: what lives where

*2026-11-20. Synthesis of the audits (02–06), the decision review (08) and the original boundary rule in
old-docs/02 ("anything per pointer-move or per frame, or touching many nodes, lives in Rust; application UI lives in
TS/React").*

## The rule

**The backend owns truth and the machine. The browser engine owns interaction. React owns only UI.**

- **Backend (Rust server)**: anything authoritative, durable, long-running, or touching the operating system —
  files, processes, git, secrets, network, AI providers.
- **Browser engine (Rust → wasm)**: anything per frame, per pointer move, or across many nodes. It holds the
  **only** client copy of the document.
- **React**: panels, dialogs, menus, transcripts, diff review. It reads view models from the engine through narrow
  selectors, never computes document geometry, and persists only preferences.

The same Rust crates (schema, doc, commands, layout, text) compile into both the server and the engine, so both
compute identical results. That deletes ~5k LOC of TypeScript mirrors, the second wasm module, and the preview
jumps.

## Where each concern lives

| Concern | Backend (Rust server) | Browser engine (wasm) | React |
|---|---|---|---|
| Document | Authoritative copy; validation; op log; snapshots; versions (git) | Replica; applies your commands immediately (optimistic, D42); previews | Reads view models |
| Commands | Canonical execution; acks canonical ops | Same registry, compiled in; local apply and dry-run previews | Dispatches intents |
| Derived results (layout, instances, variables, text measurement) | Same crates | Same crates (Skia text measurement is available in the engine) | — |
| Hit test, snapping, bounds, marquee | — | Engine queries | Overlays ask the engine |
| Rendering | PNG/PDF export, thumbnails | Skia canvas, draft ghosts per agent | — |
| Undo/redo, selection steps (D21) | Per-session history (authoritative) | Optimistic local step, reconciled | Shortcuts and menus |
| AI | Agents, providers, swarm coordination, tools, drafts, verification, admission | Ghost rendering, agent presence | Transcript, swarm lanes, review |
| Lens | Run recipes, processes, worktrees, proxy, source-map injection, code agent, git apply, capture | — | Live frames (iframes via the proxy), pick overlay, diff review |
| Files, fonts, images, secrets | Backend | Fonts and images fetched from the backend | — |
| Comments, sessions, libraries, versions | Backend store | — | UI |
| View state | — | Viewport and camera | Panel layout; preferences in localStorage |

## The protocol between them

One typed, versioned protocol generated from Rust (ts-rs), replacing today's untyped `exec(command: string, args:
Record<string, unknown>)`:

- **Up:** intents (commands with typed arguments, undo/redo, selection steps, agent requests), each with a client
  sequence number.
- **Down:** transactions (authored ops only; derived ops recomputed by each replica — see decision-review item 2),
  events (runs, agent status, comments, Lens progress) and presence, each carrying a server sequence number.
- **Resume:** a reconnecting client sends its last sequence number and gets the gap replayed or a snapshot (the
  pattern Storm uses for its event feed).
- **REST** stays for cold data (project lists, files, exports, versions).

## Team-ready seams, without team features

Build these now; they cost little and make collaboration a later addition instead of a rewrite:

1. **Participants.** Every actor — you, each AI agent thread, later teammates — is a participant with an id, a
   kind, a colour, presence (cursor, selection, viewport, current focus) and its own drafts. Build it for agents
   now; human collaborators reuse it later. (The hosted `Presence` type in `vangogh-sync/src/protocol.rs:79` is the
   starting point.)
2. **One task owns each open document** (an actor), with group commit off the hot path — the same code in local
   and hosted mode.
3. **Interfaces, local implementations.** `DocStore`, `VersionStore`, `BlobStore` and `Identity` traits with
   filesystem and single-local-user implementations in the default build. Postgres, object storage, OAuth and
   magic links go behind a `team` cargo feature, off by default.
4. **Server-authoritative property last-writer-wins** (D5/D43) with optimistic clients (D42) — already multi-client
   safe; two browser tabs are the first "team".
5. **Every transaction carries an actor** (already true: `Actor::User`, `Actor::Ai`) — attribution and permissions
   hang off it later.

## What moves

- **Into the engine:** hit testing and snapping (from TS `hitIndex`), layout previews (from `vangogh-layout-web`),
  rich-text editing rules (from `richText.ts`), vector/shape geometry (from `vector.ts`, `vectorPath.ts`,
  `shapePaths.ts`), constraints/scale placement, the commands registry (for optimistic apply), missing font/image
  queries made incremental.
- **Out of React state:** the viewport (engine camera; overlays positioned by one CSS transform), hover, transient
  previews.
- **Out of the async runtime:** file writes, history appends, snapshot serialisation, Skia snapshots for the AI,
  lint — onto blocking threads or the document actor.
- **Behind features:** hosted/team, evals, SwiftUI/Compose emitters.
