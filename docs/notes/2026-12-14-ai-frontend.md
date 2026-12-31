# AI chat and proposal review · 14 December 2026

See [Frontend architecture](../frontend.md) for shared layout, token and import rules.

## Atelier

The reference file is Atelier, 01M9P71DGT4DM6F31DHXXGEAQB. The editor conversation in 445:48 and 451:433 guides the inspector tab, session actions, message hierarchy and lower composer. The edit route in 428:243 makes scope and review behavior explicit. Codex, Claude and Pixel companion artwork comes from 325:148, 325:142 and 445:93 respectively. The app loads the SVGs via the provider and companion selectors in `styles/ai.css`.

Two separate editable proposals were staged on page 428:1 via the verified MCP connector. Acceptance belongs to the designer. These IDs are local to the staged runs until accepted.

| Frame | Run | Design decision |
| --- | --- | --- |
| 465:1 | 01M9P8XBQKWW0TJXXHNGS6GN55 | Group provider, model, effort and usage in one popover. Answer permission requests separately. Compress the composer in short windows. |
| 527:1 | 01M9TQX5BXCZXCF1EZXTM65YJW | Quick Prompt at 620 and 296 units. Put provider, scope and mode above a dedicated text input so text stays usable on a narrow canvas. |

## Ownership and behavior

- `editor/ai/SessionsSection.tsx` owns the list, detail and session actions. The empty draft omits transcript actions and unmeasured context. The measured window retains keyboard detail, the high-usage warning and continuation. `RunMessages.tsx` renders provenance, steps, scoped layers, shared references and outcomes. Long tool histories collapse with the latest live step visible.
- `components/ModelSelect.tsx`, `editor/ai/NativeScope.tsx` and `route.ts` share runtime selection and verify the submitted route. Paid usage and extra credit warnings stay visible. Provider availability, model and effort choices and rate limits depend on the metadata returned by the server. Usage and conversation context measure different things.
- `CanvasMode.tsx` supplies the same policy-adjusted Suggest or Apply choice to the session composer and Quick Prompt. Session drafts and image uploads stay keyed by project, file and session. Quick Prompt has independent input. Acknowledgements must preserve the panel the user chose while the server was responding. Escape dismisses a partial slash picker without deleting text.
- `NativeRequests.tsx` renders active requests even with chat closed. Exact external operations stay visible as inert text. Protocol identifiers are available on expansion. External effects cannot be rolled back by canvas Undo. Unrecognized request schemas retain the native JSON fallback.
- `Directions.tsx` leaves Stop and Cancel B reachable during a new pair. A resumed B requires explicit review of the saved route and scope. Accepted changes use the existing revision-aware review, commit and undo path. No automatic replay on reconnect.
- `styles/editor/{context,interact,review,runs}.css` covers telemetry, requests and proposals. Review uses the semantic review color, larger contained thumbnails, visible pressed previews, wrapping decision actions and touch-accessible per-change actions. Native rendering, suggestion geometry and conflict calculations are unchanged.

## Verification record

Used private workspaces, the debug server and isolated Vite production previews. Provider journeys used protocol fixtures and local demo agents. No live paid turn was requested.

| Coverage | Result |
| --- | --- |
| Web typecheck, import and style checks | Passed. |
| AI, review, model and settings Vitest subset | 193 passed. Repeated composer and direction subset after the shared mode change, 24 passed. |
| Demo AI, review, policy, activity, hints, verification and skills | Passed in isolated browser journeys. |
| Codex protocol fixture | Passed model and effort changes, usage, attachments and references, refusal, one-time approval, interruption, narrow layout and attribution on reload. |
| Dual-provider handoff script | Passed manual concurrent edit, switching, evidence, memory, selective acceptance, undo, redo, steering, sign-out, disabled providers, reconnect, restart, storage recovery and portable export. |
| Memory, retry and two-tab skill changes | Passed. Changed grants prevented stale retries. |
| Two directions | Passed independent preview, cancellation, explicit resume and queue recovery. |
| Long sessions | Passed 70 turns and 57 sessions, two proposals, full transcript export, paging and reload. |
| Large review | Passed 3,846 to 6,227 layers, three identical 600 by 400 canvas samples, continuous fill, undo, redo and reload. |
| Visual checks | Inspected chat at 1440 by 1024 dark, 1024 by 768 light and 840 by 600 high contrast compact. Panel scroll width and height matched client dimensions. Quick Prompt input width measured 190 CSS pixels in a 320-pixel window after the two-row layout, previously 55. |

An initial verification fixture timed out during concurrent memory-intensive runs. The serial rerun passed with unchanged timeouts. These journeys do not measure real provider latency or validate every possible external tool schema. The browser relies on the server for genuine availability, authentication, permission payloads and steering support.
