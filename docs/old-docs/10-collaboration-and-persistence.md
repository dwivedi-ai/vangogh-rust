# 10 — Collaboration & Persistence

Crates: `vangogh-sync` (protocol, client reconciliation, server apply) and `vangogh-server`. A **local
`vangogh-server` hosts documents from Phase 1** (decision D8). The browser is a sync client from day
one, and the AI runtime is a second collaborator on the same document actor. Cloud multiplayer
(Phase 6) reuses the same protocol, op log, and actors with different storage and auth.

## Phase 1: local server persistence

Each **project is a self-contained folder**: files, config, sessions, runs, comments, skills,
libraries, versions, and blobs all live inside it. The full layout is in
[15](15-app-shell-and-navigation.md#a-project-is-a-folder). The workspace keeps only a
rebuildable index (SQLite) for recents, stars, and search.

- The document actor holds the document in memory. Every transaction (human or AI-accepted) is
  appended to the op log before ack.
- **Snapshots** are rewritten periodically (e.g. every 200 transactions or 30 s idle), then the
  log is truncated. Crash recovery = snapshot + log replay.
- The browser keeps an **IndexedDB cache** of open documents and pending ops, so a brief server
  restart loses nothing and the UI stays responsive.
- **Export / Import** of a self-contained `.vangogh` (with blobs) for sharing outside the workspace.
- Projects are plain folders, so they can be versioned with git or synced by other tools.

## Phase 6: multiplayer model

We use a **server-authoritative, property-level last-writer-wins** model (the approach Figma has
described publicly), not a general-purpose CRDT.

### Why not a full CRDT (Yjs / Automerge / Loro) for the scene?

- Design documents are **trees with frequent reparenting**. Generic tree CRDTs need complex
  move semantics. A central server can simply reject cycle-creating moves.
- We need **validation** (schema, structural rules, permissions) on every change. A server that
  runs `vangogh-doc` gives that for free.
- Property-level LWW matches user intuition: "my last color wins". Conflicts on the *same
  property of the same node at the same moment* are rare and harmless.
- **Loro** remains an option for specific sub-structures (collaborative rich text) if needed.

### Protocol

```
Client                                         Server (per-document actor)
  │ connect(file, auth) ─────────────────────────► load snapshot + log tail into memory
  │ ◄──────────────────── snapshot@version N + session id (for NodeId minting)
  │ ops(tx, client_seq) ─────────────────────────► validate → apply → assign server_seq
  │ ◄──────────────────── ack(client_seq, server_seq)
  │ ◄──────────────────── broadcast ops from others (server_seq ordered)
  │ presence(cursor, selection, viewport) ◄──────► fan-out only (not persisted)
```

### Client reconciliation

- Local transactions apply **optimistically** and are queued as *pending*.
- Incoming remote ops apply in server order, **except** that properties with a pending local op
  keep the local value until it is acked (prevents flicker).
- On reject (validation failure, e.g. a reparent into a deleted node), the client rolls back that
  transaction and shows a subtle notice.
- Fractional indexing guarantees concurrent sibling inserts both survive. Ties are broken by
  appending the session id.
- Deleting a node while someone edits inside it: the delete wins, and the other user's pending ops
  on the deleted subtree are dropped. Undo can restore the subtree (the server keeps tombstones
  for a window).

### Presence

Cursor position (throttled to about 30 Hz), selection, viewport, active tool, current page,
name, and color. Presence is ephemeral (in-memory pub/sub) and never persisted. It is also how an
AI agent will appear as a collaborator later.

### Server architecture

```
               ┌───────────────┐
 WebSocket ───►│ Gateway (axum)│── auth, routing by file id
               └──────┬────────┘
                      ▼
          ┌──────────────────────────┐    one in-memory actor per open file
          │ Document actor (tokio)   │──► vangogh-doc apply/validate (same crate as client)
          │  - op log append         │──► Postgres: op log, file metadata, comments, versions
          │  - periodic snapshots    │──► Object store (S3/R2/MinIO): snapshots, blobs, thumbnails
          └──────────────────────────┘
          Headless workers: thumbnails, exports, (later) agent runtime — native vangogh-render
```

- **Sticky routing**: all clients of a file connect to the node that hosts its actor (consistent
  hashing + a registry, e.g. Redis or Postgres advisory locks).
- Actor idle → snapshot → unload. Crash → reload snapshot + log tail.

## Comments

- Anchored to a node (moves with it) or to canvas coordinates within a frame.
- Threads, @mentions, emoji reactions, resolve/reopen, notifications (in-app + email).
- Stored outside the document (Postgres), referencing node IDs. They survive node deletion as
  "orphaned" pins.
- Later: comments addressed to an AI agent are just comments with an agent mention, which is why
  they are a separate, API-accessible store.

## Version history

- Automatic checkpoints (every N minutes of activity) and **named versions**.
- View any version read-only, restore (as a new transaction set, so it is undoable), or duplicate
  from a version.
- Per-node **change history** ("who changed this and when") from the attributed op log.
- **Branching** (P2): branch = fork of the doc at version V with its own op stream. Merge =
  3-way diff per node and property, with a review UI for conflicts. The same machinery will
  power AI **suggestion branches** ([12](12-ai-native-foundations.md)).

## Accounts, permissions & sharing

- Org → Teams → Projects → Files. Roles: owner, editor, commenter, viewer (file and project
  level). Link sharing with permission levels and optional password/expiry.
- Auth: OAuth (Google/GitHub) + email magic link. SSO (SAML/OIDC) later.
- Library publishing permissions per team.

## Offline

Edits continue against the local op log while disconnected. On reconnect, pending transactions
are sent in order. The server applies or rejects each one. Long offline sessions on heavily
edited files may produce rejections, which are surfaced in a recovery panel.
