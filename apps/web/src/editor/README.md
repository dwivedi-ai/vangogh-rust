# Editor map

See the [frontend architecture](../../../../docs/frontend.md) for composition, state ownership and extension recipes.

[EditorPage.tsx](EditorPage.tsx) opens a file, registers shortcuts and connects the panels in
[shell/](shell/) to [canvas/](canvas/). The canvas owns pointer gestures, overlays and drawing.
The root stores hold editor state, view preferences and status messages shared across features.

| Change | Start here |
| --- | --- |
| Edit a selection | [doc/actions.ts](doc/actions.ts) builds on selection, geometry and command helpers. [commandSession.ts](doc/commandSession.ts) dispatches commands and coordinates undo groups. |
| Trace an AI suggestion | [ai/runs.ts](ai/runs.ts) starts a run. [review/useReview.ts](review/useReview.ts) derives the preview and [review/decisions.ts](review/decisions.ts) tracks pending decisions. |
| Change a panel | [layers/](layers/), [inspector/](inspector/), [paint/](paint/) and [text/](text/) own their controls and feature logic. |
| Inspect reusable assets | [designSystem/](designSystem/) owns local definitions. [libraries/](libraries/) handles publishing, swapping and updates. |
| Follow a file workflow | [comments/](comments/), [checks/](checks/), [versions/](versions/) and [lens/](lens/) contain the corresponding views and actions. |
| Transfer content | [clipboard/](clipboard/) handles copy, paste and import. [export/](export/) handles downloads and code previews. |

Keep endpoint paths in [the API client](../api/). Live document updates flow through
[doc/session.ts](doc/session.ts) and [doc/useFileSync.ts](doc/useFileSync.ts).
`pnpm typecheck` in `apps/web` checks static runtime imports for cycles, keeps document code
independent of React views and prevents features from importing the editor shell.
Run `pnpm test` in the same directory for the web tests.
