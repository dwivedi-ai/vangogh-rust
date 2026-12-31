# vanGogh frontend architecture

See the [theme pipeline](frontend-theme.md) and [implementation and verification record](frontend-verification.md).

## Where changes go

The route is the composition boundary. Follow one action from a button to its query or document command before adding state. Read the [engine map](../ARCHITECTURE.md) for persistence and the [editor map](../apps/web/src/editor/README.md) for the feature index.

```
packages/ui/src/
  theme/              generated foundations, semantic roles, controls, fonts
  components/         accessible primitives, layout, menus, dialogs, tooltips
apps/web/src/
  main.tsx            root providers, appearance, server and workspace gates
  router.tsx          route composition, suspension, recovery and global dialogs
  navigation*.ts*     URL matching, page context, navigation and restoration
  assets/             brand masters and provider artwork
  api/                HTTP, streams, wire types, mocks, queries and mutations
  state/              shared preferences, runtime resolution and dialog intents
  lib/                view-independent utilities and shortcut handling
  toolbar/            customizable action registry shared with settings
  components/         workspace layout, file, project and settings composites
  pages/              Home, project tabs, settings, activity, trash, screens
  styles/             application layout and feature selectors
  editor/
    EditorPage.tsx    file lifetime, registered shortcuts and shell composition
    shell/            panel placement, navigation and active tool surfaces
    doc/              commands, selections, history groups and synchronization
    canvas/           WASM rendering, overlay geometry, pointer gestures
    layers/           virtual tree, row actions and drag targets
    inspector/        selection controls with paint and text feature modules
    ai/               conversations, runtime controls, tools and permission UI
    review/           proposal projection, conflicts and acceptance
    designSystem/     document definitions, separate from app appearance
    libraries/        publication, swaps and updates
    clipboard/        paste and imports
    export/           downloads and code previews
    comments/ checks/ versions/ lens/   file workflows
```

## Ownership and flow

Pages compose features and shared composites. Editor shell imports features. Features call stores, document commands, API hooks and UI primitives. Shared state, API and utilities cannot import views. Document code cannot import TSX. Features cannot import the shell. UI has no dependency on web or the engine. Keep endpoints in api. Run the static cycle and edge checks through web typecheck. Lazy boundaries belong at file opening and expensive optional work.

React Query owns server records. Preserve revision keys and invalidate related lists on success. Navigation owns tabs and links that must survive reload. Zustand owns shared intents and durable preferences. Keep temporary text and open state local unless switching panels must preserve a draft. Subscribe to the smallest slice. File sync reconciles authoritative changes through the document session. Never copy nodes into component state to preview an AI run. Keep preview decisions keyed to run and revision. Provider approval, cost confirmation and canvas acceptance are separate events.

Pointer handlers use canvas transforms and refs. Keep hit testing and frame work out of React renders. Measure virtualized UI rows after density changes. Leave authored lengths, device pixels, zoom and native layout untouched. Preserve scroll, selection and keyboard ownership across reconnects and panel changes.

## Styling and extension recipes

- Add a primitive in packages/ui only when its contract makes sense without a file or server. Export it from the package entry. Compose existing menus and dialogs for focus restoration, dismissal and keyboard traversal. Name components in PascalCase, hooks useCamelCase, and CSS blocks by feature with __elements and --modifiers. Use descriptive accessible names on icon buttons. Prefer native controls.
- Add a feature under its owning route or editor directory. Separate API mutations, pure selectors and presentation. Pass callbacks up to the shell. Register keyboard actions in the existing registry and cover editable targets, Escape and focus return.
- Add a screen to navigation matching and router composition. Provide loading, disconnected, empty, error and read-only states. Test direct links and back navigation. Reuse PageHeader and AppLayout outside the editor.
- Add a token to the Atelier collection, export through the theme pipeline and map it to a semantic role. Keep primitive units in theme only. Use a component alias for shared constraints, such as inset radius derived from the outer radius minus padding. Use intrinsic sizing, wrapping and grid before offsets. Reuse the existing icon family and size through CSS.
- Add a theme by filling the same semantic roles, registering its saved preference and applying it before the gates mount. Verify focus, disabled, selection, AI and review states at both densities. Do not recolour document content.

## Migration and verification

Retain Vite, React, Query, Zustand, the native renderer and command registry. Replace the old fixed shell minimum and dark-only palette first. Consolidate duplicate metrics between CSS and virtual lists. Separate the large TopBar, RightPanel, LayersSection and SessionsSection by interaction ownership as they change. Split the global app and editor sheets along feature boundaries without duplicating base rules. Avoid a parallel router or replacement document model.

Run pnpm --filter @vangogh/web typecheck, test and build. Run bash scripts/bundle-size.sh --check with both WASM outputs present. Both entry and lazy groups must meet their existing compressed budgets. Use a disposable server and browser profile for e2e. Compare native Atelier exports and browser captures at matching viewport sizes, then reduce width and height independently. Exercise keyboard-only navigation, zoom, undo, concurrent edits, provider absence, long streams, cancellation and conflict recovery. Record evidence and uncovered states in [the implementation log](frontend-verification.md).
