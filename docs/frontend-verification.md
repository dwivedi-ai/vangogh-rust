# Atelier frontend implementation and verification · 14 December 2026

Start with the [frontend map](frontend.md), [theme maintenance guide](frontend-theme.md), [editor review](notes/2026-12-14-editor-shell.md) and [AI review](notes/2026-12-14-ai-frontend.md). This is a working-tree integration record. No release was published.

## Source and editable explorations

The verified MCP connector targeted [Atelier](http://127.0.0.1:7410/files/01M9P71DGT4DM6F31DHXXGEAQB). The source inventory covered eight pages, 96 top-level boards, 129 components, five sets, 426 instances, four variable collections, 37 variables and eight styles. Native board renders supplied visual references. The Pixel V derives from 419:6, app artwork from 69:20 and 69:21 and favicon variants from 70:2, 70:16 and 70:30. The sample checkout design remains document content.

New frames are separate editable suggestions. None was applied over the original work. Frame identifiers below refer to the proposal scope.

| Study | Frames | Run |
| --- | --- | --- |
| Home at 390 × 720 and 840 × 520 | 469:1, 469:19 | 01M9P8Y56QS0ED6EK1VV173EG3 |
| Editor drawers and short windows | 467:1, 467:34 | 01M9P8XMYKT9RTRFWCXZ60PC03 |
| AI runtime and short composer | 465:1 | 01M9P8XBQKWW0TJXXHNGS6GN55 |
| Font rescan | 495:1, 495:9 | 01M9TPZ6QGTYT4TGT02MD137X5 |
| File paging | 499:1, 499:7 | 01M9TQ1GWQXFXN6T46YKP1GNJK |
| Quick Prompt | 527:1 | 01M9TQX5BXCZXCF1EZXTM65YJW |

An earlier paging exploration in 497:1 and 497:7 had a two-unit overflow. If run 01M9TQ1480WMNFRX7R45YTS8H7 is visible, use the 499 study instead.

## Surface coverage and decisions

| Area | Implementation and evidence |
| --- | --- |
| Appearance and startup | Shared Geist typography, brand assets, semantic roles, CSS scale and measured overlays. Dark, Light and Dark high contrast with Default and Compact. Appearance checks cover persisted choices, keyboard focus and menus. Workspace and provider gates permit local manual work. |
| Home and navigation | Recent files, screens, active work, empty and disconnected states, create menu, All files and workspace search. Grid and list share filtering and page navigation. Limit mounted file menus to 50 per page. Exercise direct URLs, history, loading and retry. |
| Projects | File actions, published components, assets, sessions, references, guidance and project settings use server data. Tested picker, paste, drop, revision, restore, asset links, reload, backup and isolation. Published component summaries exclude unpublished definitions. |
| Settings, activity, trash and dialogs | Appearance, fonts, provider settings, workspace access and toolbar customization retain existing mutations. Activity uses actual events. Keyboard and automated accessibility checks included these routes and editor surfaces. |
| Editor | Responsive shell, tabs, toolbar, resizable panels, layers, inspectors and drawers share the existing document session. Narrow and short checks include drawing, selection, keyboard transitions and camera retention. Preview hides chrome and leaves editing enabled. Copy link is local. |
| Document tools | Browser coverage across smoke, create, move, arrange, snap, scale, auto layout, layout tools, overlays, text, shapes, vectors, booleans, masks, effects, paints, gradients, images, cross-file paste, components, variants, libraries, styles and variables. The floating variables view fits the resized viewport. Paint acknowledgements preserve newer previews. |
| Output and recovery | Project journey with PNG and PDF, native and WASM rendering comparisons, Lens local fixtures, design checks, comments, versions, screen restore and two-tab journal recovery. History and conversation share inspector space. |
| AI and review | Separate drafts and Quick Prompt, runtime selection, native permissions, steering, stop, sessions, context, skills, references, research, memory, directions, conflict paths and undo. Tested authenticated test peers and offline demo, manual edits during work, restart and sign-out. See AI review for fixtures and constraints. |

## Checks and reproduction

Use disposable workspaces. Never target a design instance with a browser suite. Build the debug server and WASM dependencies per the repository README. Run from the repository root with a local Chromium path configured.

```sh
pnpm --filter @vangogh/ui typecheck
pnpm --filter @vangogh/web typecheck
pnpm --filter @vangogh/web theme:export --check
pnpm --filter @vangogh/web test
pnpm --filter @vangogh/web build
bash scripts/bundle-size.sh --check
VANGOGH_TEST_PREVIEW=1 bash scripts/test-project-journeys.sh
```

The theme comparison alone reads the design server. Auto line height exports as 1.2 and the Label case requires CSS. Production builds shorten immutable Lucide SVG child keys to stable per-icon indices. Recheck this optimization when updating Lucide. Vite still reports a large editor chunk.

The browser evidence is cumulative across integration builds. Repositioned drawing fixtures use the measured canvas. The accessibility rerun reported zero automated violations across ten surfaces. The offline journal fixture passed blocked retry, live export and repair. Long conversation and review fixtures covered 70 turns, 57 sessions and a proposal growing from 3,846 to 6,227 layers.

The hardware WebGL run used Intel Iris Xe on an integration build before final composer and floating window adjustments. Median cold interactivity for 10 MB was 1,274.6 ms. The 100,000-node page used 301.66 MB of JS heap plus engine memory. Median pan and zoom frames were 16.5–16.7 ms with p99 up to 27.9 ms. Median hover was 0.7 ms and first hover after editing was 1 ms. All measured thresholds passed.

## Safety and remaining limits

During version-history testing an isolated server had automatic provider discovery enabled. One real Codex request to change a synthetic Login file to green may have used account quota. No Atelier document was involved. The server was stopped and the journey repeated offline. Demo-dependent browser scripts now check provider status before launching. A simulated Codex status was rejected by the guard.

Fixture results do not certify paid-provider latency, external tool schemas, all browser and assistive technology combinations or visual equivalence at every size. The styling guard checks literal values and references within its documented scope. Computed styling still requires review. No new backend contracts were introduced for hosted sharing, prototype playback, a third simultaneous direction, arbitrary scope expansion or automatic conflict rebasing.

## Final integration pass

Both package typechecks and the web production build passed. The web suite passed 1,202 tests in 163 files. Static checks covered 341 web modules and 239 files for styling and references. The Atelier export comparison and Git whitespace check passed.

The production rerun covered variables, narrow drawing, AI, review and Lens. After sharing the rem conversion between CSS and drawer logic, the narrow, appearance and accessibility suites passed again. With a 20 px default browser font at 860 px width, both drawers opened and Escape dismissed each one. The local preview was checked with an empty disposable workspace and the demo provider.

All five bundle groups passed the original +2% limit. Initial JS measured 183.9 KiB gzip and 158.8 KiB Brotli. Lazy JS measured 274.4 KiB gzip and 226.8 KiB Brotli, up 1.74% and 1.73%. Check both compressed totals before adding any import to the editor.
