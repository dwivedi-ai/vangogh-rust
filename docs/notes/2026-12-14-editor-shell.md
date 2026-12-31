# Editor implementation and verification

## Design evidence

Atelier file `01M9P71DGT4DM6F31DHXXGEAQB` supplied the desktop shell in `419:1` and alternate states in `456:5` and `457:74`. The narrow and short editable studies are `467:1` and `467:34` in proposal `01M9P8XMYKT9RTRFWCXZ60PC03`, parent `418:1`. These studies were rendered from the proposal and remain pending review. The Payment artwork belongs to the document. Page backgrounds and selections continue to render through the existing engine.

## Changes

- `editor/shell/StudioLayout.tsx` owns the resize handles, responsive drawers and return from hidden chrome. The layout uses `styles/studio.css` and dimensions in `packages/ui/src/theme/metrics.ts`. Desktop panel widths persist. On smaller windows Layers opens over the canvas, followed by the inspector at the smaller breakpoint. Opening and dismissing these drawers preserves the camera. A height-only resize keeps the composer open.
- `editor/shell/TopBar.tsx` keeps the main menu, file identity, search, undo, save status and actions. AI status and connection information subscribe independently. Preview uses the existing hide-UI command and remains an editable canvas. Copy local link uses the current file path on this server. Neither action provides hosted sharing or interactive prototype playback.
- `editor/layers` owns the page picker, virtualized list, filtering and rows. The actual rendered row height drives virtualization. The left rail opens Layers, Assets, Libraries and Variables. Skills remain available from View and AI options.
- `editor/shell/RightPanel.tsx` composes Design, Inspect and AI chat. Selection editing is split across `inspector/DesignTab.tsx`, `ShapeSections.tsx`, `ExportSection.tsx` and existing property groups. Frame presets, Comments, Versions, Design check and Review use the same inspector position. Explicit navigation from a tool that replaces the inspector returns to Move to expose the requested destination. Transitions live in `editor/store.ts`.
- The drawing toolbar and canvas footer share the center column with the canvas. The available drawing area is measured by the existing viewport system. The toolbar groups retain the full tool set and custom configuration.

## Checks

Ran Chromium against isolated production builds and disposable workspaces. The focused scripts below passed over the course of integration. AI mentions in Comments used the offline demo provider. These checks do not establish real paid-provider behavior.

| Scope | Checks in apps/web/e2e |
| --- | --- |
| Engine editing and navigation | editor-smoke, editor-create, editor-move, editor-layers, editor-arrange, editor-parity, editor-scale |
| Layout, asset and text workflows | editor-autolayout, editor-layout-tools, editor-images |
| Comments, demo AI and deep links | editor-comments |
| Automated accessibility | a11y |
| Narrow camera, keyboard and inspector transitions | editor-narrow |

To repeat the narrow check, run `node e2e/editor-narrow.mjs <output-directory>` from `apps/web` with `VANGOGH_WEB_URL` pointing to a disposable test instance. The script creates a project and a file. It verifies a real drawing gesture at 390 × 720, inspector access, Escape preserving selection and viewport, Alt+N from frame presets and AI visibility after reducing the height to 520. Desktop and intermediate layouts were also visually inspected at 1440 × 1024 and 840 × 600.

TypeScript and the shared styling check passed on the editor integration. Some browser fixtures were repositioned to stay within the new canvas bounds and to use zoom-aware document distances. Assertions on artwork size and behavior remain in place.
