# 15 — Repository workflow: one repo, branches, docs

*2026-11-20. The owner's direction: one repository only (this one), a `development` branch, occasional PRs into `main`.*

## Before (until 2026-11-20)

- A private development checkout (`vangogh`, with `docs/`, `research/`, `CLAUDE.md`, HANDOFF and TODO logs) and a
  sanitised public copy (`vangogh-public`) kept in sync by patch transfer; `/docs/`, `/research/`, `/CLAUDE.md` and
  `/.claude/` were gitignored in the public copy.
- An earlier checkout under the old name (`baby`).
- No git remote: CI (`.github/workflows/ci.yml`) had never run on GitHub.
- ~860 comments in the code cited docs that weren't in the repo; 411 commits in the public history are empty.

## Now

- This repository is the only one. It is pushed to a private GitHub repository, `vangogh-experimental`.
- `docs/old-docs/` and `docs/baby-docs/` archive earlier design specifications. `docs/research/` holds this architecture review. The top-level `research/` directory is local and ignored by Git.
- `.gitignore` no longer ignores `/docs/`.

## Branches

- **`main`** — release quality, protected; changes arrive only by PR from `development`, with CI green.
- **`development`** — integration; feature branches (`feat/…`, `fix/…`, `refactor/…`) PR into `development` with CI green.
- A periodic **release PR** `development → main` with a short changelog.
- History is never rewritten on shared branches. The 411 empty commits stay; new docs-only work goes in normal
  commits.

## Docs going forward

| Living doc | Purpose | Source |
|---|---|---|
| `ARCHITECTURE.md` (repo root) | As-built map: crates, packages, layers, entry points, invariants | [`01-system-overview.md`](01-system-overview.md), [`11-backend-frontend.md`](11-backend-frontend.md) |
| `docs/adr/NNNN-title.md` | One decision per file: context, decision, status (proposed / accepted / superseded / deprecated), consequences | D1–D46 from `old-docs/02-architecture.md`, statuses from [`08-decision-review.md`](08-decision-review.md) |
| `docs/product/lens.md` | The Lens product definition | [`09-lens.md`](09-lens.md) |
| `docs/api/` | The server ↔ web contract (until the typed protocol replaces it) | `old-docs/api/local-server-api.md` |
| `STATUS.md` | A short current-state note | replaces the 1,500-line HANDOFF log |
| GitHub Issues / Projects | Task tracking | replaces the 1,100-line TODO log |
| `CLAUDE.md` / `AGENTS.md` | Conventions for agent sessions (commands, layering rules, presubmit) | `old-docs/CLAUDE.md`, updated |

Steps:
1. Write `ARCHITECTURE.md` and convert the D-log into ADRs (one file each, statuses updated).
2. Script-rewrite code comments: `docs/NN` → the matching ADR or living doc; drop plan ids (`P2.2`, `H1 S7`,
   `UF2.8`) that carry no meaning without the old logs.
3. Add a presubmit check that every `docs/…` path cited in code exists.
4. Retire the private checkouts (`../vangogh`, `../baby`) once this repo is verified complete — archive them, don't
   delete them.

## Privacy note

`old-docs/` and `baby-docs/` mention private projects, local paths and personal workflow details. They are fine in
a private repository. Scrub them before this repository, or any fork of it, becomes public.
