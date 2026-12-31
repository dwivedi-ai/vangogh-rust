import type { ComponentPropertyDefinition, ComponentPropertyType, ComponentPropertyValue, DocMirror, Node, NodeId } from "@vangogh/engine";

/*
 * Component properties (Figma § 3, § 5; Figma-REST shaped, D30): definitions live on a set (for
 * all its variants) or on a component outside a set; keys are `Name#id` except variant
 * properties (bare names); a variant's values are in its layer name (`Size=Sm, State=Hover`).
 * Pure helpers, tested in properties.test.ts.
 */

export const PROPERTY_TYPE_LABEL: Record<ComponentPropertyType, string> = {
  variant: "Variant",
  boolean: "Boolean",
  text: "Text",
  instanceSwap: "Instance swap",
  slot: "Slot",
};

/** Figma's + menu order. */
export const PROPERTY_TYPES: readonly ComponentPropertyType[] = ["variant", "boolean", "instanceSwap", "text", "slot"];

/** "Label#12:3" → "Label"; a variant property's key is its name. */
export function propertyName(key: string): string {
  const i = key.lastIndexOf("#");
  return i > 0 ? key.slice(0, i) : key;
}

/** `Size=Sm, State=Hover` → [["Size", "Sm"], ["State", "Hover"]]; null when the name isn't variant syntax. */
export function parseVariantName(name: string): [string, string][] | null {
  const parts = name.split(",").map((p) => p.trim());
  const out: [string, string][] = [];
  for (const p of parts) {
    const eq = p.indexOf("=");
    if (eq <= 0) return null;
    out.push([p.slice(0, eq).trim(), p.slice(eq + 1).trim()]);
  }
  return out.length ? out : null;
}

/** The node that declares the properties for `id` (a main, a variant or a set): the set for a variant, else itself. */
export function propertyOwner(doc: DocMirror, id: NodeId): Node | undefined {
  const n = doc.get(id);
  if (!n) return undefined;
  if (n.kind === "component" && n.parent) {
    const p = doc.get(n.parent);
    if (p?.kind === "componentSet") return p;
  }
  return n.kind === "component" || n.kind === "componentSet" ? n : undefined;
}

export interface PropertyDef {
  key: string;
  name: string;
  def: ComponentPropertyDefinition;
}

/** Numeric order of a `session:counter` id suffix (creation order of non-variant properties). */
function idOrder(key: string): [number, number] {
  const i = key.lastIndexOf("#");
  const [a, b] = (i > 0 ? key.slice(i + 1) : "").split(":").map(Number);
  return [Number.isFinite(a) ? a! : 0, Number.isFinite(b) ? b! : 0];
}

/**
 * The owner's properties in panel order: variant properties first, in the order the default
 * variant's name lists them (Figma: they always stay above), then the others in `propertyOrder`
 * (ids; set by dragging), the rest after them in creation order.
 */
export function orderedProperties(doc: DocMirror, owner: Node): PropertyDef[] {
  const defs = owner.component?.componentPropertyDefinitions ?? {};
  const placed = owner.component?.propertyOrder ?? [];
  const all = Object.entries(defs).map(([key, def]) => ({ key, name: propertyName(key), def }));
  const first = owner.kind === "componentSet" ? doc.children(owner.id).map((c) => doc.get(c)).find((c) => c?.kind === "component") : undefined;
  const nameOrder = (first ? parseVariantName(first.name) : null)?.map(([p]) => p) ?? [];
  const variants = all.filter((p) => p.def.type === "variant").sort((a, b) => (nameOrder.indexOf(a.name) + 1 || 999) - (nameOrder.indexOf(b.name) + 1 || 999));
  const place = (key: string) => {
    const i = placed.indexOf(key.slice(key.lastIndexOf("#") + 1));
    return i < 0 ? placed.length : i;
  };
  const others = all
    .filter((p) => p.def.type !== "variant")
    .sort((a, b) => {
      const [x, y] = [idOrder(a.key), idOrder(b.key)];
      return place(a.key) - place(b.key) || x[0] - y[0] || x[1] - y[1] || a.name.localeCompare(b.name);
    });
  return [...variants, ...others];
}

/** True/False (also Yes/No, On/Off) variant values show as a toggle (Figma). */
export function toggleValues(options: readonly string[]): { on: string; off: string } | null {
  if (options.length !== 2) return null;
  const pairs: [string, string][] = [
    ["true", "false"],
    ["yes", "no"],
    ["on", "off"],
  ];
  const lower = options.map((o) => o.toLowerCase());
  for (const [on, off] of pairs) {
    const i = lower.indexOf(on);
    const j = lower.indexOf(off);
    if (i >= 0 && j >= 0) return { on: options[i]!, off: options[j]! };
  }
  return null;
}

export interface InstanceProperty extends PropertyDef {
  /** The value on this instance (its own, else the default; variants: its main's). */
  value: ComponentPropertyValue | undefined;
  /** Variant properties: the values to pick from. */
  options: readonly string[];
}

/** An instance's properties with their current values, in panel order. */
export function instanceProperties(doc: DocMirror, instance: Node): InstanceProperty[] {
  const mainId = instance.instance?.componentId;
  const main = mainId ? doc.get(mainId) : undefined;
  if (!main) return [];
  const owner = propertyOwner(doc, main.id);
  if (!owner) return [];
  const variantValues = new Map(parseVariantName(main.name) ?? []);
  const own = instance.instance?.componentProperties ?? {};
  return orderedProperties(doc, owner).map((p) => ({
    ...p,
    value: p.def.type === "variant" ? variantValues.get(p.name) : (own[p.key] ?? p.def.defaultValue),
    options: p.def.variantOptions ?? [],
  }));
}

/** The nested instances (copies inside `instance`) whose properties its panel shows: those exposed in their main. */
export function exposedInstances(doc: DocMirror, instance: NodeId): Node[] {
  const out: Node[] = [];
  const visit = (id: NodeId) => {
    for (const c of doc.children(id)) {
      const n = doc.get(c);
      if (!n) continue;
      if (n.kind === "instance" && n.instance?.isExposedInstance) out.push(n);
      visit(c);
    }
  };
  visit(instance);
  return out;
}

/** The nested instances placed in a main (by hand, not copies), which can expose their properties. */
export function nestedInstancesOf(doc: DocMirror, main: NodeId): Node[] {
  const out: Node[] = [];
  const visit = (id: NodeId) => {
    for (const c of doc.children(id)) {
      const n = doc.get(c);
      if (!n) continue;
      if (n.kind === "instance" && !n.instanceSource) {
        out.push(n);
        continue;
      }
      if (!n.instanceSource) visit(c);
    }
  };
  visit(main);
  return out;
}

/** The main component (not a copy) that holds `id`, and whether `id` is inside it (not the main itself). */
export function enclosingMain(doc: DocMirror, id: NodeId): Node | undefined {
  for (const a of doc.ancestors(id)) {
    const n = doc.get(a);
    if (n?.kind === "component") return n;
    if (n?.kind === "instance") return undefined;
  }
  return undefined;
}

/** Every main component in the file (pages first to last, layer order): the swap list. */
export function allMains(doc: DocMirror): Node[] {
  const out: Node[] = [];
  const visit = (id: NodeId) => {
    for (const c of doc.children(id)) {
      const n = doc.get(c);
      if (!n) continue;
      if (n.kind === "component" && !n.instanceSource) out.push(n);
      if (n.kind !== "instance") visit(c);
    }
  };
  for (const p of doc.pages()) visit(p);
  return out;
}

/** The name a main shows in the swap list: a variant as "Set / Prop=Value", others as their name. */
export function mainLabel(doc: DocMirror, main: Node): { group: string; label: string } {
  const p = main.parent ? doc.get(main.parent) : undefined;
  if (p?.kind === "componentSet") return { group: p.name, label: main.name };
  const i = main.name.lastIndexOf("/");
  return i > 0 ? { group: main.name.slice(0, i), label: main.name.slice(i + 1) } : { group: "", label: main.name };
}

interface VariantProblems {
  /** Variants whose names aren't `Property=Value, …` over exactly the set's variant properties (Figma: corrupted). */
  corrupted: Node[];
  /** Variants sharing one combination of values, by combination (Figma: conflicting). */
  conflicts: { values: string; variants: Node[] }[];
}

/**
 * What is wrong with a set's variants (Figma § 4): a corrupted name (bad syntax, a property the set
 * doesn't have, one missing) or several variants with the same values,
 * which instances can't tell apart. Neither blocks editing; the panel names them.
 */
export function variantProblems(doc: DocMirror, set: Node): VariantProblems {
  const defs = set.component?.componentPropertyDefinitions ?? {};
  const props = Object.entries(defs).filter(([, d]) => d.type === "variant");
  const corrupted: Node[] = [];
  const byValues = new Map<string, Node[]>();
  for (const id of doc.children(set.id)) {
    const v = doc.get(id);
    if (v?.kind !== "component") continue;
    const pairs = parseVariantName(v.name);
    const values = pairs ? new Map(pairs) : null;
    const ok =
      !!values &&
      values.size === pairs!.length &&
      values.size === props.length &&
      props.every(([name]) => values.has(name));
    if (!ok) {
      corrupted.push(v);
      continue;
    }
    const key = props.map(([name]) => `${name}=${values!.get(name)}`).join(", ");
    byValues.set(key, [...(byValues.get(key) ?? []), v]);
  }
  const conflicts = [...byValues].filter(([, vs]) => vs.length > 1).map(([values, variants]) => ({ values, variants }));
  return { corrupted, conflicts };
}

/** What a slot row says about its layers, and whether that breaks the slot's limits (guidance: an orange note, never a block). */
export function slotCount(count: number, s: { minChildren?: number | null; maxChildren?: number | null }): { label: string; breach: boolean; title?: string } {
  const label = count === 0 ? "Empty" : count === 1 ? "1 layer" : `${count} layers`;
  if (s.minChildren != null && count < s.minChildren) return { label: `${label} · min ${s.minChildren}`, breach: true, title: `This slot is meant to hold at least ${s.minChildren}.` };
  if (s.maxChildren != null && count > s.maxChildren) return { label: `${label} · max ${s.maxChildren}`, breach: true, title: `This slot is meant to hold at most ${s.maxChildren}.` };
  return { label, breach: false };
}
