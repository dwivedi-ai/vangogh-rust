# 05 — Editor Interaction

Crates and packages: `vangogh-editor` (tools, gestures, selection, snapping, in Rust) and
`@vangogh/shell` (panels, menus, in React).

## Interaction architecture

- Every **tool is a state machine** in Rust: `Idle → Hover → Pressing → Dragging → Commit/Cancel`.
  Tools receive normalized input events (pointer in canvas and screen coordinates, modifiers,
  pressure, keys) and emit:
  - **preview ops**, applied to an ephemeral overlay of the document (no undo, not synced
    except as presence),
  - **overlay primitives** (guides, handles, measurements),
  - one **transaction** on commit.
- `Esc` cancels any in-flight interaction and restores state exactly.
- **Modes** stack: `Canvas` → `TextEdit` / `VectorEdit` / `ImageCrop` / `GradientEdit` /
  `AutoLayoutEdit`. Each mode owns input until exited.
- The shell (React) handles focus, menus, and panels. When the canvas has focus, keys go to the
  engine's keymap first.

## Tools

| Tool | Key | Behavior |
|------|-----|----------|
| Move / select | `V` | Click, shift-click, marquee (Alt for contain-only), drag to move, Cmd/Ctrl deep select |
| Scale | `K` | Scale proportionally including strokes, effects, text size, and radii |
| Frame | `F` / `A` | Draw a frame. Presets panel (phones, tablets, desktop, social) |
| Section | `Shift+S` | Draw a section |
| Slice | — | Draw an export slice (in the toolbar overflow. `S` is used by Select elements) |
| Rectangle / Ellipse / Line / Arrow / Polygon / Star | `R` / `O` / `L` / `Shift+L` / — / — | Shift = constrain, Alt = from center |
| Pen | `P` | Vector networks: click for corners, drag for curves, close paths, branch from a vertex |
| Pencil | `Shift+P` | Freehand, smoothed into Béziers |
| Text | `T` | Click = auto width. Drag = fixed box |
| Image / place | `Cmd+Shift+K` | Place one or many images, click to drop each |
| Hand | `H` / hold `Space` | Pan |
| Comment | `C` | Place a comment pin. Threads can `@ai` ([16](16-ai-collaboration.md)) |
| **Select elements** | `S` | Any-depth picker. Hover outline + badge. Click opens *Comment · Ask AI to fix · Add to session · Inspect · Copy link*. Shift-click for several |
| **Visual edits** | `E` | Direct editing: text in place, floating mini-inspector (fill, text, size, weight, radius, padding, gap, align, opacity, image), drag padding and gap |
| Quick AI prompt | `Cmd+Enter` | Prompt bar on the current selection. Result is a suggestion |
| Eyedropper | `I` | Pick color from canvas (and screen via EyeDropper API where available) |

## Selection

- Click selects within the current context. Double-click enters a group or frame, or edits text
  or vectors.
- `Enter` selects children. `Shift+Enter` selects the parent. `Tab` / `Shift+Tab` cycle siblings.
- Marquee selects intersecting nodes (contained only, with Alt) at the current depth.
- `Cmd+A` selects all siblings. "Select matching layers" (`Cmd+Alt+A`) uses the same properties
  or type. "Select all with this fill/font/component/variable".
- Selection persists per page. Multiplayer selections are shown as colored outlines.
- **Mixed-value editing:** the properties panel shows "Mixed". Editing applies to all. Numeric
  fields support relative edits (`+10`, `*2`) and expressions (`100/3`).

## Transforms

- Move by drag, arrow nudge (1 px, or 10 px with Shift; configurable "big nudge").
- Resize from 8 handles. Shift = keep aspect ratio. Alt = from center. Resizing across a flip
  mirrors.
- Rotate near corners. Shift = 15° steps. Rotation origin is the bounds center (custom origin is P2).
- Flip horizontal and vertical (`Shift+H` / `Shift+V`).
- **Constraint-aware resize:** resizing a frame resizes children per their constraints, unless
  Cmd/Ctrl is held ("ignore constraints").
- **Auto layout-aware drag:** dragging inside a stack reorders, with an insertion indicator.
  Dragging out moves to absolute or another parent. Alt+drag duplicates.
- Corner-radius handles on canvas (drag inward). Per-corner with Alt.
- Auto layout padding and gap handles on canvas (drag to adjust; Shift snaps to 8; Alt applies
  symmetrically).
- Smart selection ("tidy up"): equally spaced selections show spacing handles and swap-drag
  reordering.
- Align (left/center/right/top/middle/bottom), distribute, tidy up, and pixel-snap commands.

## Snapping and measurement

Snapping uses the R-tree plus per-gesture candidate caches.

| Snap target | Default |
|-------------|---------|
| Pixel grid (integer coordinates) | On |
| Edges and centers of nearby objects (smart guides) | On |
| Equal spacing between siblings | On |
| Parent frame edges and center | On |
| Layout grid columns, rows, and gutters | On when grid visible |
| Ruler guides | On |
| Vector vertices, segment midpoints, and intersections (pen and vector edit) | On |
| Angle (Shift: 0/45/90°) | Modifier |

- Snap threshold is in **screen pixels** (e.g. 5 px), independent of zoom.
- **Measurement:** hold Alt while hovering to show distances from the selection to the hovered
  object or parent edges.
- **Rulers** (`Shift+R`): drag to create guides. Guides belong to a page or frame.

## Viewport

- Zoom range 1%–25600%. `Ctrl/Cmd + scroll` and pinch to zoom at the cursor. `Shift+0` = 100%.
  `Shift+1` = fit all. `Shift+2` = zoom to selection. `Z` + drag = marquee zoom.
- Trackpad pan, scroll (vertical), and Shift+scroll (horizontal).
- Pixel preview mode (`Ctrl+Alt+Y`), outline mode (`Cmd+Y`), and layout grid toggle (`Ctrl+G`).
- "Follow" another user's viewport (multiplayer) and presentation spotlight (P2).

## Shell layout

```
┌──────────────────────────────────────────────────────────────────────────┐
│ File menu · file name · page breadcrumb       share · present · zoom %  │
├────────────┬───────────────────────────────────────────────┬─────────────┤
│ Pages      │                                               │ Design      │
│ ────────── │                                               │ Prototype   │
│ Layers     │                CANVAS                         │ Inspect     │
│ (tree, DnD,│                                               │ ─────────── │
│ search,    │                                               │ property    │
│ rename)    │                                               │ sections…   │
│ ────────── │                                               │             │
│ Assets     │                                               │             │
│ (components│                                               │             │
│ libraries) │                     ┌──────────────────┐      │             │
│            │                     │ floating toolbar │      │             │
└────────────┴─────────────────────┴──────────────────┴──────┴─────────────┘
```

### Left sidebar
- **Pages:** add, rename, reorder, duplicate, delete, page dividers.
- **Layers:** virtualized tree (100k rows), type icons, visibility and lock toggles, drag to
  reorder or reparent, inline rename, bulk rename (find/replace, regex, numbering `$n`), search
  and filter by type, collapse all, scroll-to-selected.
- **Assets:** local and library components (grid/list, search, drag to insert), styles, variables
  entry point.

### Right sidebar: Design tab sections (context-dependent)
1. Alignment and distribution
2. Frame presets / component / instance controls (variant pickers, component properties,
   reset overrides, detach, go to main)
3. Position, size, rotation, constraints, sizing (fixed / hug / fill), min/max
4. Auto layout (direction, wrap, grid, gap, padding, alignment, distribution, clip, strokes in
   layout, canvas stacking)
5. Appearance: opacity, blend mode, corner radius (+ smoothing), visibility
6. Typography (when text): font, style, size, line height, letter spacing, paragraph spacing,
   alignment, decoration, case, OpenType features, truncation, resizing
7. Fill (multiple, reorder, style/variable binding)
8. Stroke (paints, weight, align, per side, dashes, caps, joins)
9. Effects (multiple, style binding)
10. Layout grids
11. Selection colors (all colors in the selection, editable at once)
12. Export (presets, scale, format, suffix, preview)

### Shared UI primitives (`@vangogh/ui`)
Number input with drag-scrubbing on the label, expressions, units, and mixed state. Color
picker (HSB/HSL/RGB/Hex, alpha, eyedropper, document colors, P3 indicator). Gradient editor.
Font picker (search, preview, recent, variable axes). Variable/token binding popover. Searchable
dropdowns. Virtualized tree. Context menu. Toasts.

### Command palette (`Cmd+/` or `Cmd+K`)
Searches every registered command, plus layers, components, and pages. Since every action is a
command ([02](02-architecture.md)), the palette comes almost for free. Typing a sentence that
matches no command offers "Ask AI…" with the current selection as context.

## Keyboard shortcuts (defaults, Figma-compatible)

The full list lives in `apps/web/src/editor/shortcuts.ts` (Settings ▸ Keyboard shows it, customizable). Chords that
differ between macOS and Windows/Linux come from one table, `CHORDS` (Linux uses Figma's Windows chords). Highlights:

| Action | macOS | Windows / Linux |
|--------|-------|-----------------|
| Group / ungroup | `⌘G` / `⇧⌘G` (also `⌘⌫`) | `Ctrl+G` / `Ctrl+Shift+G` (also `Ctrl+Backspace`) |
| Frame selection | `⌥⌘G` | `Ctrl+Alt+G` |
| Add / remove auto layout | `⇧A` / `⌥⇧A` | `Shift+A` / `Alt+Shift+A` |
| Duplicate (repeats the last offset and rotation step) | `⌘D` | `Ctrl+D` |
| Bring forward / to front | `⌘]` / `⌥⌘]` | `Ctrl+]` / `Ctrl+Shift+]` |
| Send backward / to back | `⌘[` / `⌥⌘[` | `Ctrl+[` / `Ctrl+Shift+[` |
| Show/hide, lock/unlock | `⇧⌘H`, `⇧⌘L` | `Ctrl+Shift+H`, `Ctrl+Shift+L` |
| Union / subtract / intersect / exclude | `⌥⇧U/S/I/E` | `Alt+Shift+U/S/I/E` |
| Flatten, outline stroke | `⌘E`, `⌥⌘O` | `Ctrl+E`, `Ctrl+Alt+O` |
| Use as mask | `⌃⌘M` | `Ctrl+Alt+M` |
| Opacity 10–100% | `1`…`9`, `0` (`00` = 0%; two quick digits = that %) | same |
| Remove fill / stroke, swap them | `⌥/`, `⇧/`, `⇧X` | `Alt+/`, `Shift+/`, `Shift+X` |
| Copy / paste properties | `⌥⌘C` / `⌥⌘V` | `Ctrl+Alt+C` / `Ctrl+Alt+V` |
| Paste over selection / paste to replace | `⇧⌘V` / `⇧⌘R` | `Ctrl+Shift+V` / `Ctrl+Shift+R` |
| Select all / inverse / all matching | `⌘A` / `⇧⌘A` / `⌥⌘A` | `Ctrl+A` / `Ctrl+Shift+A` / `Ctrl+Alt+A` |
| Align left/center/right/top/middle/bottom | `⌥A/H/D/W/V/S` | `Alt+A/H/D/W/V/S` |
| Distribute horizontal / vertical, tidy up | `⌃⌥H` / `⌃⌥V`, `⌃⌥T` | `Alt+Shift+H` / `Alt+Shift+V`, `Ctrl+Alt+T` |
| Actions (command palette) | `⌘P`, `⌘K`, `⌘/` | `Ctrl+P`, `Ctrl+K`, `Ctrl+/` |
| Show / hide UI | `⌘\` | `Ctrl+\` |
| Outline mode | `⌘Y` (also `⇧⌘O`) | `Ctrl+Y` (also `Ctrl+Shift+O`) |
| Layers / Components / Libraries | `⌥1` / `⌥2` / `⌥3` | `Alt+1` / `Alt+2` / `Alt+3` |
| Next / previous frame | `N` / `⇧N` | same |
| Undo / redo | `⌘Z` / `⇧⌘Z` | `Ctrl+Z` / `Ctrl+Shift+Z` |
| Keyboard shortcuts panel (docked, by group) | `⌃⇧?` | `Ctrl+Shift+?` |
| Focus the toolbar (then arrows, Enter picks, Esc leaves) | `F6` | `Ctrl+F6` |

Nudge amounts (arrow keys, and with ⇧) are set in Settings ▸ Keyboard (default 1 / 10 px). Preferences (main menu and
Settings ▸ Appearance ▸ Canvas): **Keep tool selected after use** (off: drawing returns to Move) and **Highlight layers
on hover** (on; a Layers-row hover still highlights its layer).

**Number fields** (Figma): drag the label (or ⌥-drag the field) to scrub. Moving the pointer up while scrubbing speeds it
up (2×), down slows it (½, then ¼); the pointer is locked, so a scrub runs past the screen edge. ⇧ = ×10, ⌥ on the label
= ×0.1. Typing math (`120+10`, `Mixed+4`) works as before.

**Linux and the window manager's drag modifier.** Desktops can claim a modifier + drag for moving and resizing
windows. GNOME uses **Super** by default (`org.gnome.desktop.wm.preferences mouse-button-modifier = '<Super>'`, checked
on Fedora 44 / GNOME on Wayland, 2026-10-09), so ⌥-drag (duplicate) and ⌥-resize (from the centre) reach vanGogh. If the
desktop uses **Alt** (some KDE setups, or GNOME changed to Alt), those gestures move the browser window instead: set the
desktop's modifier to Super (GNOME: `gsettings set org.gnome.desktop.wm.preferences mouse-button-modifier '<Super>'`;
KDE: System Settings ▸ Window Management ▸ Window Behavior ▸ Window Actions ▸ Modifier key). Settings ▸ Keyboard says
the same on Linux.

## Accessibility of the editor itself

- Shell UI is keyboard-navigable with ARIA roles. The layers tree supports full keyboard control.
- The canvas exposes a hidden, synchronized accessibility tree for selected and focused nodes
  (names, types) so screen readers can announce selection.
- High-contrast and reduced-motion support. Respects OS light/dark preference for editor chrome.
