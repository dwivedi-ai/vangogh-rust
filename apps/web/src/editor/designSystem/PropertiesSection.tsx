import { overlayMetrics } from "@vangogh/ui";
import type { ComponentPropertyType, ComponentPropertyValue, Node, NodeId, PreferredValue, SlotSettings } from "@vangogh/engine";
import {
  Button,
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
  IconButton,
  Input,
  Menu,
  MenuCheckboxItem,
  MenuContent,
  MenuItem,
  MenuLabel,
  MenuTrigger,
  NumberInput,
  Popover,
  PopoverAnchor,
  PopoverContent,
  Section,
  useCommitField,
} from "@vangogh/ui";
import { IconAdjust, IconClose, IconComponent, IconDrag, IconInstance, IconMinus, IconPencil, IconPlus, IconSlot, IconText, IconToggleOn, IconTrash, IconVariants, IconWarning } from "@vangogh/ui/icons";
import { useState, type KeyboardEvent, type ReactNode } from "react";
import { RenameField, useMenuRename } from "../../components/RenameField";
import { run } from "../doc/actions";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { SwapPicker } from "./SwapPicker";
import { useOptimistic } from "./useOptimistic";
import { moveToSlot, useDragReorder, type DragReorder } from "./dragReorder";
import { mainLabel, nestedInstancesOf, orderedProperties, PROPERTY_TYPE_LABEL, PROPERTY_TYPES, propertyOwner, variantProblems, type PropertyDef } from "./properties";
import { useEditor } from "../store";

/*
 * Properties of a main component or set (Figma § 3, § 5): the list (variants first), + ▸ a type
 * (Create component property: name and default), double-click renames, the edit panel (default,
 * a variant's values — rename, reorder — instance-swap preferred values, slot settings), right-
 * click ▸ Delete property, Add variant, and Expose properties from ▸ nested instances. Drag a
 * row's handle to reorder: variant properties stay above the others (a drop that would break that
 * lands at the edge of its kind). Every change is one command.
 */

export function PropertyGlyph({ type }: { type: ComponentPropertyType }) {
  switch (type) {
    case "variant":
      return <IconComponent />;
    case "boolean":
      return <IconToggleOn aria-hidden />;
    case "text":
      return <IconText aria-hidden />;
    case "instanceSwap":
      return <IconInstance />;
    case "slot":
      return <IconSlot aria-hidden />;
  }
}

const DEFAULT_NAME: Record<ComponentPropertyType, string> = { variant: "Property", boolean: "Show", text: "Text", instanceSwap: "Icon", slot: "Slot" };

function defaultFor(type: ComponentPropertyType): ComponentPropertyValue | undefined {
  return type === "boolean" ? true : type === "text" ? "Text" : type === "variant" ? "Default" : undefined;
}

export function PropertiesSection({ node }: { node: Node }) {
  const owner = useDoc((s) => (s.doc ? propertyOwner(s.doc, node.id) : undefined));
  const props = useDoc((s) => (s.doc && owner ? orderedProperties(s.doc, owner) : []), (a, b) => a.length === b.length && a.every((p, i) => p.key === b[i]!.key && p.def === b[i]!.def));
  const nested = useDoc((s) => (s.doc && node.kind === "component" ? nestedInstancesOf(s.doc, node.id) : []), (a, b) => a.length === b.length && a.every((n, i) => n === b[i]));
  const [creating, setCreating] = useState<ComponentPropertyType | null>(null);
  const variantCount = props.filter((p) => p.def.type === "variant").length;
  const drag = useDragReorder({
    axis: "y",
    count: props.length,
    // Variant properties stay above the others: a drop across the boundary stops at it.
    clamp: ([from], slot) => (props[from!]?.def.type === "variant" ? Math.min(slot, variantCount) : Math.max(slot, variantCount)),
    onMove: ([from], slot) => {
      const keys = moveToSlot(props, [from!], slot).map((p) => p.key);
      if (owner && keys.some((k, i) => k !== props[i]!.key)) void run({ command: "component.reorderProperties", args: { id: owner.id, keys } });
    },
  });
  if (!owner) return null;
  const exposable = nested.filter((n) => {
    const main = n.instance ? docSnapshot().doc?.get(n.instance.componentId) : undefined;
    const o = main ? propertyOwner(docSnapshot().doc!, main.id) : undefined;
    return !!o && Object.keys(o.component?.componentPropertyDefinitions ?? {}).length > 0;
  });
  return (
    <Section
      title="Properties"
      actions={
        <>
          {exposable.length ? <ExposeMenu nested={exposable} /> : null}
          <IconButton label="Add variant" icon={<IconVariants />} size="sm" onClick={() => void run({ command: "variant.add", args: { id: node.id } }, { select: true })} />
          <Popover open={creating !== null} onOpenChange={(o) => !o && setCreating(null)}>
            <Menu>
              <PopoverAnchor asChild>
                <MenuTrigger asChild>
                  <IconButton label="Create component property" icon={<IconPlus />} size="sm" />
                </MenuTrigger>
              </PopoverAnchor>
              <MenuContent align="end" onCloseAutoFocus={(e) => creating && e.preventDefault()}>
                {PROPERTY_TYPES.map((t) => (
                  <MenuItem key={t} icon={<PropertyGlyph type={t} />} onSelect={() => setCreating(t)}>
                    {PROPERTY_TYPE_LABEL[t]}
                  </MenuItem>
                ))}
              </MenuContent>
            </Menu>
            <PopoverContent className="vedit-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={focusName}>
              {creating ? <CreateProperty owner={owner.id} type={creating} taken={props.map((p) => p.name)} onDone={() => setCreating(null)} /> : null}
            </PopoverContent>
          </Popover>
        </>
      }
    >
      {owner.kind === "componentSet" ? <VariantWarnings set={owner} /> : null}
      {props.length ? (
        <div className="props" role="list" aria-label="Component properties" data-dragging={drag.from !== null || undefined} {...drag.container}>
          {props.map((p, i) => (
            <PropertyRow key={p.key} owner={owner.id} prop={p} drag={props.length > 1 ? drag : null} index={i} />
          ))}
        </div>
      ) : (
        <p className="prop-note">No properties. + adds a variant, boolean, text, instance swap or slot.</p>
      )}
    </Section>
  );
}

/** Corrupted and conflicting variants (Figma § 4): named, with Select; they never block an edit. */
function VariantWarnings({ set }: { set: Node }) {
  const problems = useDoc(
    (s) => (s.doc ? variantProblems(s.doc, set) : null),
    (a, b) => JSON.stringify(a && [a.corrupted.map((n) => n.id), a.conflicts.map((c) => c.variants.map((n) => n.id))]) === JSON.stringify(b && [b.corrupted.map((n) => n.id), b.conflicts.map((c) => c.variants.map((n) => n.id))]),
  );
  if (!problems || (!problems.corrupted.length && !problems.conflicts.length)) return null;
  const select = (ids: NodeId[]) => useEditor.getState().select(ids);
  return (
    <div className="props__warnings" role="list" aria-label="Variant problems">
      {problems.conflicts.map((c) => (
        <div key={c.values} className="props__warning" role="listitem">
          <IconWarning aria-hidden />
          <span className="props__warning-text">
            {c.variants.length} variants have the same values: <span className="u-num">{c.values}</span>. Instances can't tell them apart.
          </span>
          <Button variant="ghost" size="sm" onClick={() => select(c.variants.map((v) => v.id))}>
            Select
          </Button>
        </div>
      ))}
      {problems.corrupted.length ? (
        <div className="props__warning" role="listitem">
          <IconWarning aria-hidden />
          <span className="props__warning-text">
            {problems.corrupted.length === 1 ? <>“{problems.corrupted[0]!.name}” isn't</> : <>{problems.corrupted.length} variants aren't</>} named as <span className="u-num">Property=Value</span> for each of the set's properties.
          </span>
          <Button variant="ghost" size="sm" onClick={() => select(problems.corrupted.map((v) => v.id))}>
            Select
          </Button>
        </div>
      ) : null}
    </div>
  );
}

function ExposeMenu({ nested }: { nested: Node[] }) {
  return (
    <Menu>
      <MenuTrigger asChild>
        <IconButton label="Expose properties from nested instances" icon={<IconInstance />} size="sm" />
      </MenuTrigger>
      <MenuContent align="end">
        <MenuLabel>Expose properties from</MenuLabel>
        {nested.map((n) => (
          <MenuCheckboxItem key={n.id} checked={!!n.instance?.isExposedInstance} onSelect={(e) => e.preventDefault()} onCheckedChange={(on) => void run({ command: "component.setExposed", args: { ids: [n.id], exposed: on } })}>
            {n.name}
          </MenuCheckboxItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

function valueText(p: PropertyDef): string {
  const v = p.def.defaultValue;
  if (p.def.type === "variant") return (p.def.variantOptions ?? []).join(", ");
  if (p.def.type === "boolean") return v === true ? "True" : "False";
  if (p.def.type === "instanceSwap") {
    const doc = docSnapshot().doc;
    const main = typeof v === "string" ? doc?.get(v) : undefined;
    return main && doc ? mainLabel(doc, main).label : "None";
  }
  if (p.def.type === "slot") {
    const s = p.def.slotSettings;
    return s?.minChildren !== undefined || s?.maxChildren !== undefined ? `${s?.minChildren ?? 0}–${s?.maxChildren ?? "∞"} layers` : "Any layers";
  }
  return typeof v === "string" ? v : "";
}

function PropertyRow({ owner, prop, drag, index }: { owner: NodeId; prop: PropertyDef; drag: DragReorder | null; index: number }) {
  const [renaming, setRenaming] = useState(false);
  const [editing, setEditing] = useState(false);
  const rename = useMenuRename(() => setRenaming(true));
  const edit = useMenuRename(() => setEditing(true));
  return (
    <Popover open={editing} onOpenChange={setEditing}>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <PopoverAnchor asChild>
            <div
              className="props__row"
              role="listitem"
              data-type={prop.def.type}
              data-reorder-item
              data-drop={drag?.dropAt(index)}
              data-dragging={drag?.moving.includes(index) || undefined}
              onDoubleClick={() => setRenaming(true)}
            >
              {drag && !renaming ? (
                <span className="props__grip" aria-hidden title="Drag to reorder" {...drag.handle(index)}>
                  <IconDrag />
                </span>
              ) : null}
              <span className="props__glyph">
                <PropertyGlyph type={prop.def.type} />
              </span>
              {renaming ? (
                <RenameField
                  value={prop.name}
                  ariaLabel="Property name"
                  className="vars__rename"
                  onCommit={(name) => {
                    setRenaming(false);
                    void run({ command: "component.editProperty", args: { id: owner, key: prop.key, name } });
                  }}
                  onCancel={() => setRenaming(false)}
                />
              ) : (
                <span className="props__name u-truncate" title={PROPERTY_TYPE_LABEL[prop.def.type]}>
                  {prop.name}
                </span>
              )}
              <span className="props__value u-truncate">{valueText(prop)}</span>
              <IconButton label="Edit property" icon={<IconAdjust />} size="sm" className="props__edit" tooltip={false} onClick={() => setEditing(true)} />
            </div>
          </PopoverAnchor>
        </ContextMenuTrigger>
        <ContextMenuContent onCloseAutoFocus={(e) => (rename.onCloseAutoFocus(e), edit.onCloseAutoFocus(e))}>
          <ContextMenuItem icon={<IconAdjust />} onSelect={edit.select}>Edit property</ContextMenuItem>
          <ContextMenuItem icon={<IconPencil />} onSelect={rename.select}>Rename</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem icon={<IconTrash />} tone="danger" onSelect={() => void run({ command: "component.removeProperty", args: { id: owner, key: prop.key } })}>
            Delete property
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      <PopoverContent className="vedit-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        <EditProperty owner={owner} prop={prop} onClose={() => setEditing(false)} />
      </PopoverContent>
    </Popover>
  );
}

/* ---------- Create / edit ---------- */

/** A form opens on its name field (typing names the property), not on its Close button. */
function focusName(e: Event) {
  e.preventDefault();
  (e.target as HTMLElement).querySelector<HTMLInputElement>("input")?.focus();
}

function Panel({ title, type, onClose, children }: { title: string; type?: string; onClose: () => void; children: ReactNode }) {
  return (
    <div className="vedit" role="dialog" aria-label={title} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), onClose())}>
      <div className="vedit__head">
        <span className="vedit__title">{title}</span>
        <span className="vedit__type">{type}</span>
        <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} onClick={onClose} />
      </div>
      <div className="vedit__body">{children}</div>
    </div>
  );
}

/** A component chosen from the file's mains (instance swap defaults and preferred values). */
function ComponentChooser({ value, label, onPick }: { value: NodeId | null; label: string; onPick: (id: NodeId) => void }) {
  const [open, setOpen] = useState(false);
  const name = useDoc((s) => {
    const m = value ? s.doc?.get(value) : undefined;
    return m && s.doc ? mainLabel(s.doc, m).label : null;
  });
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <button type="button" className="props__chooser" aria-label={`${label}: ${name ?? "choose a component"}`} onClick={() => setOpen(true)}>
          <IconInstance />
          <span className="u-truncate">{name ?? "Choose a component…"}</span>
        </button>
      </PopoverAnchor>
      <PopoverContent className="vpick-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        <SwapPicker
          title={label}
          current={value}
          onPick={(id) => {
            setOpen(false);
            onPick(id);
          }}
          onClose={() => setOpen(false)}
        />
      </PopoverContent>
    </Popover>
  );
}

function DefaultEditor({ type, value: saved, onChange: commit }: { type: ComponentPropertyType; value: ComponentPropertyValue | undefined; onChange: (v: ComponentPropertyValue) => unknown }) {
  const [value, show] = useOptimistic(saved);
  const onChange = (v: ComponentPropertyValue) => {
    show(v, Promise.resolve(commit(v)));
  };
  if (type === "boolean")
    return (
      <label className="vedit__check">
        <input type="checkbox" checked={value === true} onChange={(e) => onChange(e.currentTarget.checked)} />
        {value === true ? "True" : "False"}
      </label>
    );
  if (type === "instanceSwap") return <ComponentChooser value={typeof value === "string" ? value : null} label="Default instance" onPick={onChange} />;
  if (type === "slot") return <p className="vedit__note">A slot has no default: instances fill it with layers of their own.</p>;
  return <CommitInput label="Default value" value={typeof value === "string" ? value : ""} onCommit={onChange} />;
}

function CommitInput({ label, value, onCommit, autoFocus }: { label: string; value: string; onCommit: (v: string) => void; autoFocus?: boolean }) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    const d = draft;
    setDraft(null);
    if (d !== null && d !== value) onCommit(d);
  };
  const field = useCommitField({ commit, cancel: () => setDraft(null) });
  return <Input aria-label={label} value={draft ?? value} autoFocus={autoFocus} onChange={(e) => setDraft(e.target.value)} onBlur={field.onBlur} onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => (e.stopPropagation(), field.onKeyDown(e))} />;
}

function CreateProperty({ owner, type, taken, onDone }: { owner: NodeId; type: ComponentPropertyType; taken: readonly string[]; onDone: () => void }) {
  const base = DEFAULT_NAME[type];
  const [name, setName] = useState(() => {
    if (!taken.includes(base)) return base;
    for (let i = 2; ; i++) if (!taken.includes(`${base} ${i}`)) return `${base} ${i}`;
  });
  const [value, setValue] = useState<ComponentPropertyValue | undefined>(defaultFor(type));
  const ok = name.trim().length > 0 && (type !== "instanceSwap" || typeof value === "string") && !(type === "variant" && /[=,]/.test(name));
  const create = async () => {
    if (!ok) return;
    const res = await run({
      command: "component.addProperty",
      args: { id: owner, type, name: name.trim(), ...(value !== undefined ? { defaultValue: value } : {}), ...(type === "instanceSwap" && typeof value === "string" ? { preferredValues: [{ type: "component", key: value }] } : {}) },
    });
    if (res) onDone();
  };
  return (
    <Panel title="Create component property" type={PROPERTY_TYPE_LABEL[type]} onClose={onDone}>
      <label className="vedit__label" htmlFor="prop-name">
        Name
      </label>
      <Input id="prop-name" aria-label="Property name" autoFocus value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => (e.stopPropagation(), e.key === "Enter" && void create())} />
      {type === "slot" ? null : <span className="vedit__label">{type === "variant" ? "Value" : "Default value"}</span>}
      <DefaultEditor type={type} value={value} onChange={setValue} />
      <Button variant="primary" size="sm" className="props__submit" disabled={!ok} onClick={() => void create()}>
        Create property
      </Button>
    </Panel>
  );
}

function EditProperty({ owner, prop, onClose }: { owner: NodeId; prop: PropertyDef; onClose: () => void }) {
  const edit = (args: Record<string, unknown>) => run({ command: "component.editProperty", args: { id: owner, key: prop.key, ...args } });
  const t = prop.def.type;
  return (
    <Panel title="Edit property" type={PROPERTY_TYPE_LABEL[t]} onClose={onClose}>
      <label className="vedit__label">Name</label>
      <CommitInput key={`n:${prop.name}`} label="Property name" value={prop.name} onCommit={(name) => name.trim() && edit({ name: name.trim() })} />
      {t === "variant" ? (
        <VariantValues options={prop.def.variantOptions ?? []} onRename={(from, to) => edit({ renameValue: { from, to } })} onReorder={(variantOptions) => edit({ variantOptions })} />
      ) : t === "slot" ? (
        <SlotEditor settings={prop.def.slotSettings ?? {}} onChange={(slotSettings) => edit({ slotSettings })} />
      ) : (
        <>
          <span className="vedit__label">Default value</span>
          <DefaultEditor type={t} value={prop.def.defaultValue} onChange={(defaultValue) => edit({ defaultValue })} />
        </>
      )}
      {t === "instanceSwap" ? <PreferredValues values={prop.def.preferredValues ?? []} onChange={(preferredValues) => edit({ preferredValues })} /> : null}
    </Panel>
  );
}

function VariantValues({ options, onRename, onReorder }: { options: readonly string[]; onRename: (from: string, to: string) => void; onReorder: (o: string[]) => void }) {
  const drag = useDragReorder({ axis: "y", count: options.length, onMove: (from, slot) => onReorder(moveToSlot(options, from, slot)) });
  return (
    <>
      <span className="vedit__label">Values</span>
      <div className="props__values" role="list" aria-label="Values" {...drag.container}>
        {options.map((o, i) => (
          <div key={o} className="props__value-row" role="listitem" data-reorder-item data-drop={drag.dropAt(i)} data-dragging={drag.moving.includes(i) || undefined}>
            {options.length > 1 ? (
              <span className="props__grip props__grip--value" aria-hidden title="Drag to reorder" {...drag.handle(i)}>
                <IconDrag />
              </span>
            ) : null}
            <CommitInput label={`Value ${o}`} value={o} onCommit={(to) => to.trim() && to.trim() !== o && onRename(o, to.trim())} />
          </div>
        ))}
      </div>
    </>
  );
}

function PreferredValues({ values, onChange }: { values: readonly PreferredValue[]; onChange: (v: PreferredValue[]) => void }) {
  return (
    <>
      <span className="vedit__label">Preferred values</span>
      <div className="props__values">
        {values.map((v) => (
          <div key={v.key} className="props__value-row">
            <ComponentChooser value={v.key} label="Preferred value" onPick={(key) => onChange(values.map((x) => (x.key === v.key ? { type: "component", key } : x)))} />
            <IconButton label="Remove preferred value" icon={<IconMinus />} size="sm" tooltip={false} onClick={() => onChange(values.filter((x) => x.key !== v.key))} />
          </div>
        ))}
        <ComponentChooser value={null} label="Add preferred value" onPick={(key) => !values.some((x) => x.key === key) && onChange([...values, { type: "component", key }])} />
      </div>
    </>
  );
}

function SlotEditor({ settings: saved, onChange }: { settings: SlotSettings; onChange: (s: SlotSettings) => unknown }) {
  const [settings, show] = useOptimistic(saved);
  const set = (patch: Partial<SlotSettings>) => {
    const next = { ...settings, ...patch };
    show(next, Promise.resolve(onChange(next)));
  };
  return (
    <>
      <span className="vedit__label">Layers (guidance, not enforced)</span>
      <div className="grid2">
        <NumberInput ariaLabel="Minimum layers" label="Min" min={0} precision={0} value={settings.minChildren ?? 0} onChange={(v) => set({ minChildren: v || undefined })} />
        <NumberInput ariaLabel="Maximum layers" label="Max" min={0} precision={0} zeroLabel="∞" value={settings.maxChildren ?? 0} onChange={(v) => set({ maxChildren: v || undefined })} />
      </div>
      <label className="vedit__check">
        <input type="checkbox" checked={!!settings.displayEmptyByDefault} onChange={(e) => set({ displayEmptyByDefault: e.currentTarget.checked })} />
        By default, display empty slots
      </label>
      <label className="vedit__check">
        <input type="checkbox" checked={!!settings.stretchChildOnInsert} onChange={(e) => set({ stretchChildOnInsert: e.currentTarget.checked })} />
        By default, fill items on the counter axis
      </label>
      <label className="vedit__check">
        <input type="checkbox" checked={!!settings.allowPreferredValuesOnly} onChange={(e) => set({ allowPreferredValuesOnly: e.currentTarget.checked })} />
        Only allow preferred instances
      </label>
    </>
  );
}
