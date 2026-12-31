import { overlayMetrics } from "@vangogh/ui";
import type { DocMirror, Node, NodeId } from "@vangogh/engine";
import { Button, IconButton, Menu, MenuContent, MenuItem, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger, Popover, PopoverAnchor, PopoverContent, Section, useCommitField } from "@vangogh/ui";
import { IconChevronDown, IconComponent, IconComponentSet, IconInstance, IconMore, IconNewComponents, IconReset, IconResetAll, IconToMain, IconUnlink, IconUpload } from "@vangogh/ui/icons";
import { useState, type KeyboardEvent } from "react";
import { run } from "../doc/actions";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { CHORDS } from "../../lib/shortcuts";
import { InstanceProperties } from "./InstanceProperties";
import { enclosingMain } from "./properties";
import { LayerProperties } from "./LayerProperties";
import { PropertiesSection } from "./PropertiesSection";
import { SwapPicker } from "./SwapPicker";
import { enabledLibraries } from "../libraries/model";
import { LibraryUpdateRow } from "../libraries/LibraryUpdateRow";
import { createComponent, createComponentSet, createMultipleComponents, detachInstances, goToMain, mainOf, pushToMain, resetChanges, restoreComponent, unitLabel } from "./componentActions";

/*
 * The component section at the top of the Design tab (Figma UI3 order, § 2): for an instance the
 * component's name over its source ("Local instance"), Go to main on hover, ⋯ ▸ Reset (each
 * changed property, then Reset all changes) / Push changes to main component / Detach instance,
 * and Restore component when its main was deleted; for a layer inside an instance, that layer's
 * changes; for a main or a set, its description. Property controls come in 5.W4.
 */

/** The instance placed by hand that `id` belongs to (Rust `Doc::outer_instance`). */
export function outerInstance(doc: DocMirror, id: NodeId): NodeId | null {
  const n = doc.get(id);
  if (!n) return null;
  if (!n.instanceSource) return n.kind === "instance" ? id : null;
  for (const a of doc.ancestors(id)) {
    const p = doc.get(a);
    if (p?.kind === "instance" && !p.instanceSource) return a;
  }
  return null;
}

/** The override units the Reset menu lists for `id`: an outer instance's all, a layer's own (a nested instance's and its layers'). */
export function changedUnits(doc: DocMirror, id: NodeId): string[] {
  const outer = outerInstance(doc, id);
  const overrides = outer ? doc.get(outer)?.instance?.overrides : undefined;
  if (!outer || !overrides) return [];
  const n = doc.get(id)!;
  const path = (n.instanceSource ?? []).join(";");
  const units = new Set<string>();
  for (const [key, list] of Object.entries(overrides)) {
    const mine = outer === id || key === path || (n.kind === "instance" && key.startsWith(`${path};`));
    if (mine) for (const u of list) units.add(u);
  }
  return [...units].sort();
}

function CreateComponentButton({ nodes }: { nodes: readonly Node[] }) {
  const frames = nodes.filter((n) => n.kind === "frame" || n.kind === "component").length;
  if (nodes.length < 2)
    return <IconButton label="Create component" shortcut={CHORDS.createComponent} icon={<IconComponent />} size="sm" onClick={() => void createComponent()} />;
  return (
    <span className="ds-create">
      <IconButton label="Create component" shortcut={CHORDS.createComponent} icon={<IconComponent />} size="sm" onClick={() => void createComponent()} />
      <Menu>
        <MenuTrigger asChild>
          <IconButton label="Create component options" icon={<IconChevronDown />} size="sm" className="ds-create__more" />
        </MenuTrigger>
        <MenuContent align="end">
          <MenuItem icon={<IconComponent />} shortcut={CHORDS.createComponent} onSelect={() => void createComponent()}>
            Create component
          </MenuItem>
          <MenuItem icon={<IconNewComponents />} onSelect={() => void createMultipleComponents()}>Create multiple components</MenuItem>
          <MenuItem icon={<IconComponentSet />} disabled={frames < 2 || frames !== nodes.length} onSelect={() => void createComponentSet()}>
            Create component set
          </MenuItem>
        </MenuContent>
      </Menu>
    </span>
  );
}

/** The title section's action: Create component for layers that aren't components already. */
export function ComponentTitleAction({ nodes }: { nodes: readonly Node[] }) {
  // Several mains outside sets: Combine as variants (Figma § 5).
  const doc = docSnapshot().doc;
  const loose = nodes.length >= 2 && nodes.every((n) => n.kind === "component" && !n.instanceSource && doc?.get(n.parent ?? "")?.kind !== "componentSet");
  if (loose)
    return (
      <Button variant="secondary" size="sm" onClick={() => void run({ command: "componentSet.combineAsVariants", args: { ids: nodes.map((n) => n.id) } }, { select: true })}>
        Combine as variants
      </Button>
    );
  // Plain layers, not inside a main (mains don't nest).
  const plain = nodes.every((n) => n.kind !== "component" && n.kind !== "componentSet" && n.kind !== "instance" && !n.instanceSource && n.kind !== "slice" && !(doc && enclosingMain(doc, n.id)));
  return nodes.length && plain ? <CreateComponentButton nodes={nodes} /> : null;
}

export function ComponentSection({ nodes }: { nodes: readonly Node[] }) {
  if (nodes.length !== 1) return null;
  const n = nodes[0]!;
  if (n.kind === "instance") return <InstancePanel node={n} />;
  if (n.instanceSource) return <InsideInstancePanel node={n} />;
  if (n.kind === "component" || n.kind === "componentSet")
    return (
      <>
        <MainPanel node={n} />
        <PropertiesSection node={n} />
      </>
    );
  return <LayerProperties node={n} />;
}

function ResetMenu({ id, units }: { id: NodeId; units: readonly string[] }) {
  return (
    <MenuSub>
      <MenuSubTrigger icon={<IconReset />} disabled={!units.length}>
        Reset
      </MenuSubTrigger>
      <MenuSubContent>
        {units.map((u) => (
          <MenuItem key={u} icon={<IconReset />} onSelect={() => void resetChanges([id], [u])}>
            Reset {unitLabel(u)}
          </MenuItem>
        ))}
        {units.length ? <MenuSeparator /> : null}
        <MenuItem icon={<IconResetAll />} onSelect={() => void resetChanges([id])}>Reset all changes</MenuItem>
      </MenuSubContent>
    </MenuSub>
  );
}

function InstancePanel({ node }: { node: Node }) {
  const main = useDoc((s) => (node.instance ? s.doc?.get(node.instance.componentId) : undefined));
  const set = useDoc((s) => (main?.parent ? s.doc?.get(main.parent) : undefined));
  const units = useDoc((s) => (s.doc ? changedUnits(s.doc, node.id) : []), (a, b) => a.join() === b.join());
  const nested = !!node.instanceSource;
  // A library's component: the library's name (Figma shows where an instance comes from).
  const fileKey = (set?.kind === "componentSet" ? set.library : undefined)?.fileKey ?? main?.library?.fileKey;
  const libraryName = useDoc((s) => (fileKey && s.doc ? (enabledLibraries(s.doc).find((l) => l.fileKey === fileKey)?.name ?? "From another file") : null));
  const name = set?.kind === "componentSet" ? set.name : (main?.name ?? node.name);
  const description = (set?.kind === "componentSet" ? set.component?.description : undefined) || main?.component?.description;
  return (
    <Section title="Instance">
      <div className="ds-head" data-missing={!main || undefined}>
        <IconInstance />
        <div className="ds-head__text">
          <SwapButton instance={node} name={name} />
          <span className="ds-head__source">{main ? (nested ? "Nested instance" : (libraryName ?? "Local instance")) : "Main component missing"}</span>
        </div>
        {main ? <IconButton label="Go to main component" shortcut={CHORDS.goToMain} icon={<IconToMain />} size="sm" className="ds-head__goto" onClick={() => goToMain(node.id)} /> : null}
        <Menu>
          <MenuTrigger asChild>
            <IconButton label="More actions" icon={<IconMore />} size="sm" />
          </MenuTrigger>
          <MenuContent align="end">
            <ResetMenu id={node.id} units={units} />
            <MenuItem icon={<IconUpload />} disabled={!main || nested || !units.length} onSelect={() => void pushToMain(node.id)}>
              Push changes to main component
            </MenuItem>
            <MenuSeparator />
            <MenuItem icon={<IconUnlink />} shortcut={CHORDS.detachInstance} onSelect={() => void detachInstances([node.id])}>
              Detach instance
            </MenuItem>
          </MenuContent>
        </Menu>
      </div>
      {main && !nested ? <LibraryUpdateRow instance={node.id} /> : null}
      {main ? null : (
        <div className="ds-missing">
          <p>Its main component was deleted. The instance keeps its layers.</p>
          <Button variant="secondary" size="sm" onClick={() => void restoreComponent(node.id)}>
            Restore component
          </Button>
        </div>
      )}
      {description ? <p className="ds-desc">{description}</p> : null}
      <InstanceProperties instance={node} />
      {units.length ? (
        <p className="ds-changes">
          {units.length === 1 ? "1 change" : `${units.length} changes`} from the main: {units.map(unitLabel).join(", ")}
        </p>
      ) : null}
    </Section>
  );
}

/** The component name: clicking it opens the swap list (Figma). */
function SwapButton({ instance, name }: { instance: Node; name: string }) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <button type="button" className="ds-head__name ds-head__swap u-truncate" title={`${name} — click to swap`} aria-label={`${name}: swap instance`} onClick={() => setOpen(true)}>
          {name}
          <IconChevronDown aria-hidden />
        </button>
      </PopoverAnchor>
      {/* Left of the panel, like the other pickers (the name sits 24 px in from the panel's edge). */}
      <PopoverContent className="vpick-pop" side="left" align="start" sideOffset={overlayMetrics.component} onOpenAutoFocus={(e) => e.preventDefault()}>
        <SwapPicker
          current={instance.instance?.componentId ?? null}
          onPick={(component) => {
            setOpen(false);
            if (component !== instance.instance?.componentId) void run({ command: "instance.swap", args: { id: instance.id, component } });
          }}
          onClose={() => setOpen(false)}
        />
      </PopoverContent>
    </Popover>
  );
}

function InsideInstancePanel({ node }: { node: Node }) {
  const outer = useDoc((s) => (s.doc ? outerInstance(s.doc, node.id) : null));
  const outerNode = useDoc((s) => (outer ? s.doc?.get(outer) : undefined));
  const units = useDoc((s) => (s.doc ? changedUnits(s.doc, node.id) : []), (a, b) => a.join() === b.join());
  const source = mainOf(node.id);
  return (
    <Section title="Instance">
      <div className="ds-head">
        <IconInstance />
        <div className="ds-head__text">
          <span className="ds-head__name u-truncate">{outerNode?.name ?? "Instance"}</span>
          <span className="ds-head__source">A layer of this instance</span>
        </div>
        {source ? <IconButton label="Go to main component" shortcut={CHORDS.goToMain} icon={<IconToMain />} size="sm" className="ds-head__goto" onClick={() => goToMain(node.id)} /> : null}
        <Menu>
          <MenuTrigger asChild>
            <IconButton label="More actions" icon={<IconMore />} size="sm" />
          </MenuTrigger>
          <MenuContent align="end">
            <ResetMenu id={node.id} units={units} />
          </MenuContent>
        </Menu>
      </div>
      {units.length ? <p className="ds-changes">This layer's changes: {units.map(unitLabel).join(", ")}</p> : null}
    </Section>
  );
}

function MainPanel({ node }: { node: Node }) {
  const inSet = useDoc((s) => (node.parent ? s.doc?.get(node.parent)?.kind === "componentSet" : false));
  const description = node.component?.description ?? "";
  return (
    <Section title={node.kind === "componentSet" ? "Component set" : inSet ? "Variant" : "Component"}>
      <div className="ds-head">
        {node.kind === "componentSet" ? <IconComponentSet /> : <IconComponent />}
        <div className="ds-head__text">
          <span className="ds-head__name u-truncate">{node.name}</span>
          <span className="ds-head__source">{node.kind === "componentSet" ? "Main component set" : "Main component"}</span>
        </div>
      </div>
      {inSet ? null : <Description id={node.id} value={description} />}
    </Section>
  );
}

function Description({ id, value }: { id: NodeId; value: string }) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    const d = draft;
    setDraft(null);
    if (d !== null && d.trim() !== value) void run({ command: "component.setDescription", args: { id, description: d.trim() } });
  };
  const field = useCommitField({ commit, cancel: () => setDraft(null) });
  return (
    <textarea
      className="ds-desc-field"
      aria-label="Component description"
      placeholder="Describe when to use it"
      rows={2}
      value={draft ?? value}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={field.onBlur}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter" && !e.shiftKey) {
          e.preventDefault();
          e.currentTarget.blur();
        } else if (e.key === "Escape") field.onKeyDown(e as unknown as KeyboardEvent<HTMLInputElement>);
      }}
    />
  );
}
