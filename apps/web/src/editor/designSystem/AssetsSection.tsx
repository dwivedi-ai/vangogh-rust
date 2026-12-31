import { overlayMetrics } from "@vangogh/ui";
import type { Definitions, LibraryItem, LibrarySummary, Node, NodeId } from "@vangogh/engine";
import { Button, ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger, IconButton, Input, Menu, MenuContent, MenuLabel, MenuRadioGroup, MenuRadioItem, MenuTrigger, Popover, PopoverAnchor, PopoverContent, ScrollArea, Select, Skeleton } from "@vangogh/ui";
import { useQuery } from "@tanstack/react-query";
import { IconAdjust, IconChevronRight, IconComponent, IconComponentSet, IconHidden, IconLibraryBook, IconSearch, IconVisible } from "@vangogh/ui/icons";
import { memo, useCallback, useMemo, useRef, useState, type DragEvent, type ReactNode } from "react";
import { queryClient } from "../../api/client";
import { errorMessage, useLibraries } from "../../api/queries";
import { useApp } from "../../state/app";
import { canvasSize } from "../canvas/viewport";
import { run } from "../doc/actions";
import { screenToWorld } from "../doc/geometry";
import type { DocSnapshot } from "../doc/session";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { assetFolders, insertedMain, libraryFolders, sameFolders, type Asset, type AssetFolder } from "./assets";
import { NodeThumb } from "./NodeThumb";
import { parseVariantName } from "./properties";
import { definitionsQuery, insertLibraryInstance, libraryDefinitions } from "../libraries/actions";
import { copiedComponents, enabledLibraries } from "../libraries/model";
import { useLibrariesModal } from "../libraries/state";
import { useLibraryStatus } from "../libraries/status";
import { LibraryThumb } from "../libraries/UpdatesView";
import { useEditor } from "../store";

/*
 * Assets (Figma § 10, ⌥2): the file's components — a set is one asset — in folders mirroring
 * where they live (page ▸ top-level frame), then each library the file uses, then components it
 * copied in from other files (a paste). Searchable, a grid of pictures or a list. Drag one onto
 * the canvas for an instance under the pointer (into the frame there; into an auto-layout flow at
 * the line; ⌥ over an instance swaps it, keeping text). Click one for its details: a picture, the
 * description, for a set the variant to insert, and Insert instance. A library component comes
 * in with what it uses (`instance.create`'s `from`), once.
 */

/** A library's component being dragged: which library, which item. */
interface LibraryDrag {
  file: string;
  item: string;
}

/** The asset being dragged (dataTransfer can't be read during dragover): what the canvas drops. */
export const assetDrag: { current: { id: NodeId; w: number; h: number; library?: LibraryDrag } | null } = { current: null };
export const ASSET_TYPE = "application/x-vangogh-asset";

const NO_FOLDERS: AssetFolder[] = [];
const sameCopies = (a: Map<string, Node[]>, b: Map<string, Node[]>) =>
  a.size === b.size && [...a].every(([k, list]) => b.get(k)?.length === list.length && list.every((n, i) => b.get(k)![i] === n));

export function AssetsSection() {
  const [query, setQuery] = useState("");
  const view = useApp((s) => s.assetView);
  const status = useLibraryStatus();
  const folders = useDoc(
    useCallback((s: DocSnapshot) => (s.doc ? assetFolders(s.doc, query) : NO_FOLDERS), [query]),
    sameFolders,
  );
  const anyLocal = useDoc((s) => (s.doc ? assetFolders(s.doc).length > 0 : false));
  const enabled = useDoc((s) => (s.doc ? enabledLibraries(s.doc) : []));
  const libs = useLibraries(enabled.length > 0);
  const available = useMemo(() => {
    const byId = new Map((libs.data ?? []).map((l) => [l.fileId, l]));
    return enabled.map((e) => byId.get(e.fileKey)).filter((l): l is LibrarySummary => !!l);
  }, [enabled, libs.data]);
  const skip = useMemo(() => new Set(available.map((l) => l.fileId)), [available]);
  const copied = useDoc(useCallback((s: DocSnapshot) => (s.doc ? copiedComponents(s.doc, skip) : new Map<string, Node[]>()), [skip]), sameCopies);
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const toggle = (key: string) =>
    setClosed((c) => {
      const n = new Set(c);
      if (n.has(key)) n.delete(key);
      else n.add(key);
      return n;
    });
  const shownFolders = useMemo(() => folders.map((f) => ({ ...f, assets: f.assets.filter((a) => !a.hidden) })).filter((f) => f.assets.length), [folders]);
  const hiddenAssets = useMemo(() => folders.flatMap((f) => f.assets.filter((a) => a.hidden)), [folders]);
  const q = query.trim().toLowerCase();
  const matches = (name: string) => !q || name.toLowerCase().includes(q);
  const libraryComponents = available.map((l) => ({ lib: l, items: l.items.filter((i) => (i.kind === "component" || i.kind === "componentSet") && matches(i.name)) }));
  // Copies of files that aren't enabled libraries: pasted from another file.
  const pasted = [...copied].filter(([file]) => !enabled.some((e) => e.fileKey === file)).flatMap(([, nodes]) => nodes);
  const anything = anyLocal || enabled.length > 0 || pasted.length > 0;
  const nothingMatches = !!q && !folders.length && libraryComponents.every((l) => !l.items.length) && ![...copied.values()].some((list) => list.some((n) => matches(n.name)));
  // Q-03 737:1: the rail already names the panel, so search and the view tools sit directly below it.
  // With nothing to search, the panel says so in one line and offers the libraries (the audit's empty state).
  if (!anything)
    return (
      <div className="assets-empty">
        <p className="assets-empty__text">No local components yet.</p>
        <Button onClick={() => useLibrariesModal.getState().show("libraries")}>Browse libraries</Button>
      </div>
    );
  return (
    <>
      <div className="assets-tools">
        <Input icon={<IconSearch />} placeholder="Search assets" aria-label="Search assets" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.key === "Escape" && query && (e.stopPropagation(), setQuery(""))} />
        <span className="rail__item">
          <IconButton label="Libraries" shortcut="Alt+3" icon={<IconLibraryBook />} onClick={() => useLibrariesModal.getState().show(status.changed ? "updates" : undefined)} />
          {status.changed || status.unpublished ? <span className="rail__badge rail__badge--info rail__badge--sm" aria-hidden="true" /> : null}
        </span>
        <Menu>
          <MenuTrigger asChild>
            <IconButton label="View settings" icon={<IconAdjust />} />
          </MenuTrigger>
          <MenuContent align="end">
            <MenuLabel>View</MenuLabel>
            <MenuRadioGroup value={view} onValueChange={(v) => useApp.getState().setAssetView(v as "grid" | "list")}>
              <MenuRadioItem value="grid">Grid</MenuRadioItem>
              <MenuRadioItem value="list">List</MenuRadioItem>
            </MenuRadioGroup>
          </MenuContent>
        </Menu>
      </div>
      <ScrollArea>
        {nothingMatches ? (
          <p className="assets__none">Nothing matches “{query.trim()}”.</p>
        ) : (
          <div className="assets" data-view={view}>
            {folders.length ? <div className="assets__section">Local components</div> : null}
            {shownFolders.map((f) => (
              <Folder key={f.path} label={f.path.split(" / ").join(" › ")} open={!closed.has(f.path) || !!q} onToggle={() => toggle(f.path)}>
                {f.assets.map((a) => (
                  <AssetTile key={a.id} asset={a} />
                ))}
              </Folder>
            ))}
            {hiddenAssets.length ? (
              // Figma: Hide when publishing moves an asset here (it stays usable in this file).
              <Folder label="Hidden" open={!closed.has("hidden") || !!q} onToggle={() => toggle("hidden")}>
                {hiddenAssets.map((a) => (
                  <AssetTile key={a.id} asset={a} />
                ))}
              </Folder>
            ) : null}
            {enabled.map((e) => {
              const entry = libraryComponents.find((l) => l.lib.fileId === e.fileKey);
              const key = `lib:${e.fileKey}`;
              if (!entry) {
                // Enabled but not published anymore (or not reachable): the copies this file has.
                if (libs.isLoading) return <Skeleton key={key} width="100%" height="var(--ui-size-60)" />;
                const own = (copied.get(e.fileKey) ?? []).filter((n) => matches(n.name));
                if (q && !own.length) return null;
                return (
                  <section key={key} className="assets__library" aria-label={e.name}>
                    <div className="assets__section">{e.name}</div>
                    <p className="assets__note">{libs.isError ? `Couldn't load the library. ${errorMessage(libs.error)}` : "Not available right now — showing what this file has of it."}</p>
                    {own.length ? (
                      <div className="assets__items" role="list">
                        {own.map((n) => (
                          <AssetTile key={n.id} asset={copiedAsset(n)} />
                        ))}
                      </div>
                    ) : null}
                  </section>
                );
              }
              if (q && !entry.items.length) return null;
              return (
                <Folder key={key} label={entry.lib.fileName} heading nested open={!closed.has(key) || !!q} onToggle={() => toggle(key)}>
                  {entry.items.length ? (
                    // As in the library's file: page ▸ frame (pages A–Z).
                    libraryFolders(entry.items).map((f) => {
                      const items = f.items.map((i) => <LibraryTile key={i.key} lib={entry.lib} item={i} />);
                      if (!f.path)
                        return (
                          <div key="" className="assets__items" role="list">
                            {items}
                          </div>
                        );
                      const sub = `${key}/${f.path}`;
                      return (
                        <Folder key={sub} label={f.path.split(" / ").join(" › ")} open={!closed.has(sub) || !!q} onToggle={() => toggle(sub)}>
                          {items}
                        </Folder>
                      );
                    })
                  ) : (
                    <p className="assets__note">No components. Its styles and variables are in the Design tab's pickers.</p>
                  )}
                </Folder>
              );
            })}
            {pasted.some((n) => matches(n.name)) ? (
              <Folder label="From other files" heading open={!closed.has("pasted") || !!q} onToggle={() => toggle("pasted")}>
                {pasted
                  .filter((n) => matches(n.name))
                  .map((n) => (
                    <AssetTile key={n.id} asset={copiedAsset(n)} />
                  ))}
              </Folder>
            ) : null}
          </div>
        )}
      </ScrollArea>
    </>
  );
}

function copiedAsset(n: Node): Asset {
  const variants = n.kind === "componentSet" ? (docSnapshot().doc?.children(n.id).length ?? 0) : 0;
  return { id: n.id, name: n.name, description: n.component?.description ?? "", variants, names: [n.name] };
}

/** A folder of assets; `nested`: its children are folders of their own (a library's pages). */
function Folder({ label, open, onToggle, heading, nested, children }: { label: string; open: boolean; onToggle: () => void; heading?: boolean; nested?: boolean; children: ReactNode }) {
  return (
    <section className="assets__folder" aria-label={label}>
      <button type="button" className="assets__folder-head" data-heading={heading || undefined} aria-expanded={open} onClick={onToggle}>
        <IconChevronRight data-open={open || undefined} aria-hidden />
        <span className="u-truncate">{label}</span>
      </button>
      {open ? (
        nested ? (
          children
        ) : (
          <div className="assets__items" role="list">
            {children}
          </div>
        )
      ) : null}
    </section>
  );
}

/**
 * Esc in a tile's details puts focus back on the tile (keyboard users keep their place); other
 * closes (Insert, a click on the canvas) leave focus where they put it.
 */
function useReturnOnEscape() {
  const tile = useRef<HTMLButtonElement>(null);
  const escaped = useRef(false);
  return {
    tile,
    onEscapeKeyDown: () => void (escaped.current = true),
    onCloseAutoFocus: (e: Event) => {
      e.preventDefault();
      if (escaped.current) tile.current?.focus();
      escaped.current = false;
    },
  };
}

const AssetTile = memo(function AssetTile({ asset }: { asset: Asset }) {
  const [open, setOpen] = useState(false);
  const { tile, ...focusBack } = useReturnOnEscape();
  const icon = asset.variants ? <IconComponentSet /> : <IconComponent />;
  const onDragStart = (e: DragEvent) => {
    const main = docSnapshot().doc && insertedMain(docSnapshot().doc!, asset.id);
    assetDrag.current = { id: asset.id, w: main?.size.w ?? 100, h: main?.size.h ?? 100 };
    e.dataTransfer.effectAllowed = "copy";
    e.dataTransfer.setData(ASSET_TYPE, asset.id);
    e.dataTransfer.setData("text/plain", asset.name);
    setOpen(false);
  };
  // Hide when publishing (Figma § 10): a flag; a `.`/`_` name is hidden by its name (rename to show it).
  const flagged = !!docSnapshot().doc?.get(asset.id)?.component?.hiddenFromPublishing;
  const byName = !!asset.hidden && !flagged;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <PopoverAnchor asChild>
            <button
              ref={tile}
              type="button"
              role="listitem"
              className="asset"
              data-hidden={asset.hidden || undefined}
              title={[asset.name, asset.description, asset.hidden ? "Hidden when publishing" : ""].filter(Boolean).join("\n")}
              draggable
              onDragStart={onDragStart}
              onDragEnd={() => (assetDrag.current = null)}
              onClick={() => setOpen(true)}
            >
              <NodeThumb id={asset.id} alt="" className="asset__thumb" fallback={icon} />
              <span className="asset__name u-truncate">{asset.name}</span>
            </button>
          </PopoverAnchor>
        </ContextMenuTrigger>
        <ContextMenuContent>
          <ContextMenuItem icon={asset.hidden ? <IconVisible /> : <IconHidden />} disabled={byName} hint={byName ? "Its name starts with . or _" : undefined} onSelect={() => void run({ command: "library.setHidden", args: { ids: [asset.id], hidden: !flagged } })}>
            {asset.hidden ? "Show when publishing" : "Hide when publishing"}
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      <PopoverContent className="asset-pop" side="right" align="start" sideOffset={overlayMetrics.library} {...focusBack}>
        {open ? <AssetDetails asset={asset} onDone={() => setOpen(false)} /> : null}
      </PopoverContent>
    </Popover>
  );
});

/** The variant dropdowns of a set (Figma's playground, its choosing part): `variants` are the set's mains. */
function VariantChoice({ variants, main, onPick }: { variants: readonly Node[]; main: Node | undefined; onPick: (id: NodeId) => void }) {
  const props = useMemo(() => {
    const names = new Map<string, Set<string>>();
    for (const v of variants) for (const [k, val] of parseVariantName(v.name) ?? []) names.set(k, (names.get(k) ?? new Set()).add(val));
    return [...names].map(([name, values]) => ({ name, values: [...values] }));
  }, [variants]);
  const current = new Map(parseVariantName(main?.name ?? "") ?? []);
  const pick = (name: string, value: string) => {
    const want = new Map(current).set(name, value);
    const v =
      variants.find((x) => {
        const m = new Map(parseVariantName(x.name) ?? []);
        return [...want].every(([k, val]) => m.get(k) === val);
      }) ?? variants.find((x) => new Map(parseVariantName(x.name) ?? []).get(name) === value);
    if (v) onPick(v.id);
  };
  return (
    <>
      {props.map((p) => (
        <label key={p.name} className="asset-details__prop">
          <span className="u-truncate">{p.name}</span>
          <Select<string> ariaLabel={p.name} value={current.get(p.name) ?? p.values[0]!} onChange={(v) => pick(p.name, v)} options={p.values.map((v) => ({ value: v, label: v }))} />
        </label>
      ))}
    </>
  );
}

/** Where Insert instance puts it: the middle of the view, on the page (Figma; U21 for its exact place). */
function viewCenter(size: { w: number; h: number }): { parent: NodeId; x: number; y: number } | null {
  const st = useEditor.getState();
  if (!st.pageId) return null;
  const c = screenToWorld(st.viewport, { x: canvasSize.width / 2, y: canvasSize.height / 2 });
  return { parent: st.pageId, x: Math.round(c.x - size.w / 2), y: Math.round(c.y - size.h / 2) };
}

/** Figma's component details fly-out: picture, description, the variant to insert, Insert instance. */
function AssetDetails({ asset, onDone }: { asset: Asset; onDone: () => void }) {
  const doc = useDoc((s) => s.doc);
  const variants = useMemo(() => (doc && asset.variants ? doc.children(asset.id).map((v) => doc.get(v)!).filter((v) => v?.kind === "component") : []), [doc, asset]);
  const [choice, setChoice] = useState<NodeId | null>(null);
  const main = choice ?? (doc ? insertedMain(doc, asset.id)?.id : null) ?? asset.id;
  const insert = async () => {
    onDone();
    const m = docSnapshot().doc?.get(main);
    const at = m && viewCenter(m.size);
    if (at) await run({ command: "instance.create", args: { component: main, ...at } }, { select: true });
  };
  return (
    <div className="asset-details" role="dialog" aria-label={asset.name}>
      <NodeThumb key={main} id={main} alt="" className="asset-details__thumb" fallback={asset.variants ? <IconComponentSet /> : <IconComponent />} />
      <p className="asset-details__name">{asset.name}</p>
      {asset.description ? <p className="asset-details__desc">{asset.description}</p> : null}
      <VariantChoice variants={variants} main={doc?.get(main)} onPick={setChoice} />
      <Button size="sm" onClick={() => void insert()}>
        Insert instance
      </Button>
    </div>
  );
}

/* ---------- A library's components ---------- */

/** The main an item inserts (a set's top-left variant), from its definitions. */
function libraryMain(defs: Definitions | undefined, item: string): Node | undefined {
  if (!defs) return undefined;
  const n = defs.definitions.find((d) => d.id === item);
  if (n?.kind !== "componentSet") return n;
  const vs = defs.definitions.filter((d) => d.parent === item && d.kind === "component");
  return vs.sort((a, b) => a.transform.f - b.transform.f || a.transform.e - b.transform.e)[0];
}


const LibraryTile = memo(function LibraryTile({ lib, item }: { lib: LibrarySummary; item: LibraryItem }) {
  const [open, setOpen] = useState(false);
  const { tile, ...focusBack } = useReturnOnEscape();
  const onDragStart = (e: DragEvent) => {
    const main = libraryMain(queryClient.getQueryData<Definitions>(definitionsQuery(lib.fileId, [item.key]).queryKey), item.key);
    assetDrag.current = { id: item.key, w: main?.size.w ?? 100, h: main?.size.h ?? 100, library: { file: lib.fileId, item: item.key } };
    e.dataTransfer.effectAllowed = "copy";
    e.dataTransfer.setData(ASSET_TYPE, item.key);
    e.dataTransfer.setData("text/plain", item.name);
    setOpen(false);
  };
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <button
          ref={tile}
          type="button"
          role="listitem"
          className="asset"
          title={[item.name, item.description, `From ${lib.fileName}`].filter(Boolean).join("\n")}
          draggable
          // A drag needs the definitions (the main's size, `from`): ask as the press starts.
          onPointerDown={() => void libraryDefinitions(lib.fileId, [item.key]).catch(() => undefined)}
          onDragStart={onDragStart}
          onDragEnd={() => (assetDrag.current = null)}
          onClick={() => setOpen(true)}
        >
          <LibraryThumb file={lib.fileId} node={item.key} version={lib.version} alt="" className="asset__thumb" fallback={item.kind === "componentSet" ? <IconComponentSet /> : <IconComponent />} />
          <span className="asset__name u-truncate">{item.name}</span>
        </button>
      </PopoverAnchor>
      <PopoverContent className="asset-pop" side="right" align="start" sideOffset={overlayMetrics.library} {...focusBack}>
        {open ? <LibraryAssetDetails lib={lib} item={item} onDone={() => setOpen(false)} /> : null}
      </PopoverContent>
    </Popover>
  );
});

function LibraryAssetDetails({ lib, item, onDone }: { lib: LibrarySummary; item: LibraryItem; onDone: () => void }) {
  const defs = useQuery(definitionsQuery(lib.fileId, [item.key]));
  const variants = useMemo(() => (defs.data?.definitions ?? []).filter((d) => d.parent === item.key && d.kind === "component"), [defs.data, item.key]);
  const [choice, setChoice] = useState<NodeId | null>(null);
  const main = (choice ? variants.find((v) => v.id === choice) : undefined) ?? libraryMain(defs.data, item.key);
  const [error, setError] = useState<string | null>(null);
  const insert = async () => {
    const at = main && viewCenter(main.size);
    if (!at || !main) return;
    const err = await insertLibraryInstance(lib.fileId, item.key, main.id, at);
    if (err) setError(err);
    else onDone();
  };
  return (
    <div className="asset-details" role="dialog" aria-label={item.name}>
      <LibraryThumb key={main?.id ?? item.key} file={lib.fileId} node={main?.id ?? item.key} version={lib.version} alt="" className="asset-details__thumb" fallback={item.kind === "componentSet" ? <IconComponentSet /> : <IconComponent />} />
      <p className="asset-details__name">{item.name}</p>
      <p className="asset-details__desc">From {lib.fileName}</p>
      {item.description ? <p className="asset-details__desc">{item.description}</p> : null}
      {defs.isError ? <p className="libs__error">{errorMessage(defs.error)}</p> : <VariantChoice variants={variants} main={main} onPick={setChoice} />}
      {error ? <p className="libs__error">{error}</p> : null}
      <Button size="sm" disabled={!main} loading={defs.isLoading} onClick={() => void insert()}>
        Insert instance
      </Button>
    </div>
  );
}
