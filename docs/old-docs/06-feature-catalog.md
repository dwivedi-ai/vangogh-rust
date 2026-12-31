# 06 — Feature Catalog

The complete checklist for the foundation. Each item has a **priority** and a **phase**.

- **P0** — required for the phase to ship. **P1** — expected by professionals, ship soon after.
  **P2** — differentiator or polish, can wait.
- **Phase** numbers:
  1 App shell + canvas core · 2 AI collaboration v0 · 3 Vectors/text/paint · 4 Layout ·
  5 Design system · 6 Cloud & multiplayer · 7 Prototyping & handoff · 8 Extensibility.
- From Phase 2 on, every new command is also exposed as an AI tool. That is not repeated per row.

## 0. App shell ([15](15-app-shell-and-navigation.md))

| Feature | Pri | Ph |
|---------|-----|----|
| Home: Recents, Drafts, Starred, search | P0 | 1 |
| Projects list and project page (local: folders on disk) | P0 | 1 |
| File cards with thumbnails, create/rename/duplicate/move/delete, Trash | P0 | 1 |
| Grid and list views, filters, sort | P1 | 1 |
| Screens overview per file | P1 | 1 |
| Screens strip on Home (recent screens across files) | P2 | 2 |
| Editor chrome: top bar, left panel with icon rail (Sessions · Layers · Components · Libraries · Skills), right Design/Prototype/Inspect | P0 | 1 |
| Screen header above every screen: name + device dropdown (Desktop / Tablet / Phone / Custom) + menu | P0 | 1 |
| Device switch: resize to preset, duplicate as device variant | P0 | 1 |
| Ask AI to adapt for device (from screen header) | P1 | 2 |
| Project = self-contained folder (config, sessions, runs, comments, skills, libraries, versions) | P0 | 1 |
| App UI theme: dark neutrals + Adobe-style accents ([18](18-ui-theme.md)) | P0 | 1 |
| Data-driven floating toolbar, default **Quick Edit** set (Move, Select elements, Visual edits, …) | P0 | 1 |
| Additional toolbar sets (Design, Review, Prototype, Dev, user-defined) | P1 | 2 |
| Settings: account, appearance, devices, storage, keyboard | P0 | 1 |
| Multi-file tabs | P2 | 3 |
| Templates for new files | P2 | 5 |

## 1. Document & canvas

| Feature | Pri | Ph |
|---------|-----|----|
| Infinite canvas with pages (add/rename/reorder/duplicate/delete) | P0 | 1 |
| Page background color | P0 | 1 |
| Zoom 1%–25600%, zoom to fit/selection/100%, pinch and trackpad | P0 | 1 |
| Rulers and guides (page and frame-level) | P1 | 4 |
| Pixel grid and pixel preview | P1 | 3 |
| Outline (wireframe) mode | P2 | 3 |
| Minimap / page overview | P2 | 7 |
| Document color profile (sRGB / Display P3) | P1 | 3 |
| Local autosave + crash recovery | P0 | 1 |
| File open/save to `.vangogh`, JSON debug form | P0 | 1 |
| Schema migrations | P0 | 1 |

## 2. Layers & structure

| Feature | Pri | Ph |
|---------|-----|----|
| Frames (clip content, fills, nested) | P0 | 1 |
| Frame presets (devices, social, paper) | P1 | 1 |
| Groups (group/ungroup, pass-through blend) | P0 | 1 |
| Sections (organize, colored, dev status) | P1 | 4 |
| Layers panel: tree, reorder/reparent DnD, rename, hide, lock | P0 | 1 |
| Virtualized layers tree (100k rows) | P0 | 1 |
| Bulk rename (find/replace, regex, numbering) | P1 | 3 |
| Layer search and filter by type | P1 | 3 |
| Select matching layers, select all with same property | P1 | 3 |
| Copy/paste within and across files with ID remap | P0 | 1 |
| Paste to replace, paste over selection, copy/paste properties | P1 | 3 |
| Duplicate with smart offset repetition | P1 | 1 |
| Masks: vector, alpha, luminance | P0 | 3 |

## 3. Selection & transform

| Feature | Pri | Ph |
|---------|-----|----|
| Click, shift-click, marquee, deep select, enter/exit groups | P0 | 1 |
| Move, resize, rotate with modifiers (Shift, Alt) | P0 | 1 |
| Scale tool (proportional incl. strokes/effects/text) | P1 | 3 |
| Flip H/V | P0 | 1 |
| Arrow-key nudge (configurable big nudge) | P0 | 1 |
| Align, distribute, tidy up | P0 | 1 |
| Smart selection: spacing handles, swap reorder | P1 | 4 |
| Mixed-value multi-edit; math expressions in inputs | P0 | 1 |
| Custom rotation origin | P2 | 3 |

## 4. Snapping & measurement

| Feature | Pri | Ph |
|---------|-----|----|
| Smart guides (edges/centers of nearby objects) | P0 | 1 |
| Pixel snapping | P0 | 1 |
| Equal-spacing snapping | P1 | 1 |
| Snap to layout grids and ruler guides | P1 | 4 |
| Alt-hover distance measurement | P0 | 1 |
| Vector vertex/segment/intersection snapping | P1 | 3 |

## 5. Shapes & vectors

| Feature | Pri | Ph |
|---------|-----|----|
| Rectangle, ellipse, line, arrow, polygon, star | P0 | 1 |
| Ellipse arcs (start/sweep/inner ratio: donuts and pies) | P1 | 3 |
| Corner radius (uniform and per-corner) | P0 | 1 |
| Corner smoothing (iOS-style squircles) | P1 | 3 |
| Pen tool with vector networks | P0 | 3 |
| Vector edit mode: vertices, handles, mirroring modes, bend tool, paint bucket for regions | P0 | 3 |
| Pencil (freehand, smoothed) | P1 | 3 |
| Boolean ops: union/subtract/intersect/exclude (live, editable) | P0 | 3 |
| Flatten, outline stroke | P0 | 3 |
| Per-vertex corner radius | P1 | 3 |
| Stroke arrowheads/endpoints (several styles) | P1 | 3 |
| Shape builder / simplify path | P2 | 3 |
| Variable-width strokes, brushes | P2 | — |

## 6. Paint, stroke & effects

| Feature | Pri | Ph |
|---------|-----|----|
| Solid fills, multiple fills, reorder, per-fill opacity/visibility | P0 | 1 |
| Linear, radial, angular, diamond gradients with on-canvas handles | P0 | 3 |
| Image fills: fill/fit/crop/tile, rotation | P0 | 3 |
| Image adjustments (exposure, contrast, saturation, temperature, tint, highlights, shadows) | P1 | 3 |
| Image crop mode on canvas | P1 | 3 |
| Video fills | P2 | 7 |
| Strokes: weight, align in/center/out, per-side weights, dashes, caps, joins, miter | P0 | 1–3 |
| Layer opacity and 16 blend modes (+ pass-through) | P0 | 3 |
| Drop shadow (spread, show behind transparent), inner shadow | P0 | 3 |
| Layer blur, background blur | P0 | 3 |
| Progressive blur, noise, texture, glass | P2 | 3+ |
| Selection colors panel | P1 | 3 |
| Color picker: HSB/HSL/RGB/Hex, alpha, eyedropper, document colors | P0 | 1 |

## 7. Text & typography

| Feature | Pri | Ph |
|---------|-----|----|
| Text tool: auto width, auto height, fixed size | P0 | 1 |
| Rich text spans (per-range font, size, weight, color, decoration) | P0 | 3 |
| Font loading: bundled + Google Fonts catalog | P0 | 1 |
| Local fonts (Local Font Access API / desktop) and uploaded team fonts | P1 | 3/6 |
| Font fallback chain (emoji, CJK, Arabic, Devanagari…) | P0 | 3 |
| Line height, letter spacing, paragraph spacing, paragraph indent | P0 | 3 |
| Horizontal and vertical alignment | P0 | 1 |
| Text case, decoration (underline/strikethrough, style/offset/thickness) | P1 | 3 |
| Ordered and unordered lists with nesting | P1 | 3 |
| OpenType features (ligatures, tabular numbers, stylistic sets…) | P1 | 3 |
| Variable fonts (axes: weight, width, optical size, custom) | P1 | 3 |
| Truncation with ellipsis and max lines | P1 | 3 |
| Vertical trim (cap height to baseline) | P1 | 3 |
| Bidi and RTL text, IME composition | P0 | 3 |
| Hyperlinks in text | P1 | 7 |
| Find and replace text across the file | P1 | 3 |
| Missing font detection and replacement dialog | P0 | 3 |
| Spell check | P2 | 3 |
| Text on path | P2 | — |

## 8. Layout

| Feature | Pri | Ph |
|---------|-----|----|
| Constraints (left/right/both/center/scale × top/bottom/both/center/scale) | P0 | 4 |
| Auto layout: horizontal/vertical, gap, padding, alignment | P0 | 4 |
| Sizing: fixed / hug / fill per axis | P0 | 4 |
| Wrap with row gap | P0 | 4 |
| Space-between ("auto" gap) | P0 | 4 |
| Absolute-positioned children in auto layout | P0 | 4 |
| Min/max width/height | P0 | 4 |
| Text baseline alignment | P1 | 4 |
| Strokes included in layout; canvas stacking order | P1 | 4 |
| Grid auto layout (tracks: fixed/fr/hug, spans, gaps) | P1 | 4 |
| Layout grids: columns, rows, uniform grid; stretch/left/center/right | P0 | 4 |
| On-canvas padding/gap handles; reorder by drag | P0 | 4 |
| Suggest auto layout from absolute layout ("frame selection with auto layout") | P1 | 4 |

## 9. Components & design system

| Feature | Pri | Ph |
|---------|-----|----|
| Create component, instances, go to main, detach | P0 | 5 |
| Overrides (fills, text, visibility, effects, nested swaps) with reset | P0 | 5 |
| Override preservation when swapping between similar components | P0 | 5 |
| Variants (component sets) with variant properties | P0 | 5 |
| Component properties: boolean, text, instance swap, variant | P0 | 5 |
| Preferred values for instance swap | P1 | 5 |
| Exposed nested instance properties | P1 | 5 |
| Slots (free-form content areas inside components) | P1 | 5 |
| Component descriptions and documentation links | P1 | 5 |
| Styles: color/paint, text, effect, grid | P0 | 5 |
| Variables: color, number, string, boolean | P0 | 5 |
| Variable collections with modes (light/dark, brand, density) | P0 | 5 |
| Variable aliasing, scoping, code syntax names | P0 | 5 |
| Mode switching per frame/page with inheritance | P0 | 5 |
| Variables bound to: fills, strokes, radius, size, gap, padding, opacity, text props, visibility | P0 | 5 |
| Expressions in variables (math, conditionals) | P2 | 7 |
| Import/export tokens (W3C Design Tokens format) | P1 | 5 |
| Assets panel: browse, search, drag to insert | P0 | 5 |
| Team libraries: publish, version, update notifications, accept updates | P0 | 6 |
| Library swap (rebind to a different library) | P1 | 6 |
| Library analytics (usage) | P2 | 6 |

## 10. Collaboration & cloud

| Feature | Pri | Ph |
|---------|-----|----|
| Accounts, teams, projects, files browser | P0 | 6 |
| Real-time multiplayer editing | P0 | 6 |
| Live cursors, selections, names; follow mode; spotlight | P0 | 6 |
| Cursor chat / emotes | P2 | 6 |
| Comments: pinned to nodes or coordinates, threads, resolve (local) | P0 | 1 |
| Comment mentions and notifications (multi-user) | P0 | 6 |
| Version history: autosave checkpoints, named versions, restore, duplicate from version | P0 | 6 |
| Branching and merging | P2 | 6+ |
| Sharing: link permissions (view/comment/edit), invite | P0 | 6 |
| Offline editing with sync on reconnect | P1 | 6 |
| Thumbnails and file previews | P0 | 6 |
| Audit trail of changes (actor attribution) | P1 | 6 |

## 11. Prototyping

| Feature | Pri | Ph |
|---------|-----|----|
| Flows with starting points | P0 | 7 |
| Triggers: on click/tap, hover, press, drag, key/gamepad, after delay, mouse enter/leave | P0 | 7 |
| Actions: navigate, back, open/close/swap overlay, scroll to, open link | P0 | 7 |
| Transitions: instant, dissolve, smart animate, move in/out, push, slide | P0 | 7 |
| Easing curves, custom bézier, spring presets | P0 | 7 |
| Interactive components (variant-to-variant interactions) | P0 | 7 |
| Scroll behavior: overflow scroll, fixed/sticky elements | P0 | 7 |
| Overlays: position, background, close on outside click | P0 | 7 |
| Variables in prototypes: set variable, conditional actions, multiple actions | P1 | 7 |
| Device frames and presentation view; mobile prototype viewer | P0 | 7 |
| Prototype sharing links and comments in presentation | P1 | 7 |

## 12. Dev handoff & export

| Feature | Pri | Ph |
|---------|-----|----|
| Export PNG/JPG/WebP (scales, suffixes), SVG, PDF | P0 | 1–3 |
| Batch export, slices, export presets per node | P0 | 3 |
| Inspect panel: dimensions, spacing redlines, typography, colors, tokens | P0 | 7 |
| Code snippets: CSS, Tailwind, React/JSX, SwiftUI, Jetpack Compose | P1 | 7 |
| Token-aware code (variables → CSS custom properties / theme refs) | P0 | 7 |
| Dev status (ready for dev / changed since), annotations, measurements | P1 | 7 |
| Compare changes between versions for a frame | P2 | 7 |
| Asset download (SVG/PNG) from inspect | P0 | 7 |
| Import SVG, images (PNG/JPG/WebP/GIF/AVIF) | P0 | 1–3 |
| Import Figma via REST API JSON (best effort) | P2 | 8 |

## 13. Extensibility & automation

| Feature | Pri | Ph |
|---------|-----|----|
| Command registry with typed schemas (internal) | P0 | 1 |
| Command palette over the registry | P0 | 1 |
| Headless CLI: open, render, export, validate, run scripts | P0 | 1 |
| Public plugin SDK (sandboxed) | P0 | 8 |
| Plugin UI panels (iframe) | P0 | 8 |
| Plugin data storage on nodes | P0 | 8 |
| REST API for files, comments, images | P1 | 8 |
| Webhooks (file updated, comment, library publish) | P2 | 8 |
| MCP server exposing commands and queries | P0 | 8 |
| Customizable keyboard shortcuts | P1 | 3 |

## 14. Human–AI collaboration ([16](16-ai-collaboration.md), [17](17-claude-adapter-integration.md))

| Feature | Pri | Ph |
|---------|-----|----|
| Select elements tool: any-depth picker, hover outline + badge + popover | P0 | 1 |
| Visual edits tool: in-place text, floating mini-inspector, drag padding and gap | P0 | 1 |
| Visual edits ✨ field (describe the change → scoped run) | P1 | 2 |
| Element popover actions: Comment · Ask AI to fix · Add to session · Inspect · Copy link | P0 | 2 |
| `@ai` in comment threads; AI replies with suggestion cards | P0 | 2 |
| **Sessions** section in the left panel: create, run, continue, fork, archive, export | P0 | 2 |
| Session composer with context chips (elements, screens, files, comments, tokens, images) | P0 | 2 |
| @-mentions for layers/screens/components, #-mentions for tokens/styles | P1 | 2 |
| Live run steps with canvas highlights | P0 | 2 |
| Quick prompt on selection (`Cmd+Enter`) | P0 | 2 |
| Skills: built-in set, project and user skills (SKILL.md), `/` invoke, context menu | P0 | 2 |
| Skills panel: browse, edit, run on selection, evals | P1 | 2 |
| Suggestions as drafts: ghost overlay, before/after/diff, accept/reject whole, node, or property | P0 | 2 |
| Review panel for all pending suggestions | P0 | 2 |
| Fork a session from any message | P1 | 2 |
| Run tracking: per-file Activity, workspace `/activity`, undo run, "what the AI saw" | P0 | 2 |
| Usage display and rate-limit pause from the provider | P0 | 2 |
| Scopes, budgets, destructive-change gate, suggest-by-default, pause AI | P0 | 2 |
| Provider settings: claude-adapter sidecar health / Anthropic API key | P0 | 2 |
| Multiple alternatives (`propose_options`) | P1 | 3 |
| Design review: lint + AI critique posted as comments with Fix buttons | P1 | 5 |
| AI as a visible multiplayer collaborator to all users | P0 | 6 |
| Org AI policies (modes, scopes, budgets) | P1 | 6 |
| External agents via MCP with the same scopes, drafts, and tracking | P0 | 8 |

## 15. Quality & accessibility tooling (for designs)

| Feature | Pri | Ph |
|---------|-----|----|
| Contrast checker (WCAG) for text against background | P1 | 7 |
| Semantic annotations (role, label) on nodes | P1 | 5 |
| Design lint: detached styles, unbound colors, off-scale spacing | P1 | 8 |
| Color-blindness simulation preview | P2 | 7 |

## Explicitly out of scope (foundation)

Whiteboards and stickies, slides, site publishing, widgets, raster painting, 3D, motion timeline
editor (beyond prototype transitions), and AI image generation (for the foundation).
