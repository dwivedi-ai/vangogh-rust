import type { MaskType, BlendMode, Node, NodeId } from "@vangogh/engine";
import { IconButton, Menu, MenuContent, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuTrigger, NumberInput, Section, Select } from "@vangogh/ui";
import { IconBlend, IconMinus, IconPercent, IconPin, IconStar, IconTriangle } from "@vangogh/ui/icons";
import { Fragment, useRef } from "react";
import { booleanSelection, exec, numberBinding, previewNodes, run } from "../doc/actions";
import { canCombine } from "../doc/selection";
import { BOOLEAN_OPS } from "../layers/booleans";
import { POLYGON_POINTS_MAX, POLYGON_POINTS_MIN, STAR_INNER_RADIUS } from "../doc/polygon";
import { usePreview } from "../doc/preview";
import { docSnapshot, sameItems, useDoc } from "../doc/useFileSync";
import { flowParent } from "../doc/layout";

import { common, asNumber } from "./values";

/* ---------- Sections ---------- */

export function BooleanSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const doc = docSnapshot().doc;
  const allBooleans = nodes.length > 0 && nodes.every((n) => n.kind === "booleanOp");
  if (!doc || (!allBooleans && !canCombine(doc, ids))) return null;
  const current = allBooleans ? common(nodes, (n) => n.boolean?.op ?? "union") : null;
  return (
    <Section title="Boolean">
      <div className="bool-row" role="group" aria-label={allBooleans ? "Boolean operation" : "Combine shapes"}>
        {BOOLEAN_OPS.map((b) => (
          <IconButton
            key={b.op}
            label={allBooleans ? b.label : `${b.label} selection`}
            shortcut={b.shortcut}
            icon={b.icon}
            size="md"
            active={allBooleans ? current === b.op : undefined}
            onClick={() => booleanSelection(b.op)}
          />
        ))}
      </div>
    </Section>
  );
}

const MASK_TYPES: { value: MaskType; label: string; hint: string }[] = [
  { value: "alpha", label: "Alpha", hint: "Opacity" },
  { value: "vector", label: "Vector", hint: "Outline" },
  { value: "luminance", label: "Luminance", hint: "Brightness" },
];

/** Mask layers: how they mask (alpha / vector outline / luminance) and a way back to a plain layer. */
export function MaskSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  if (!nodes.length || !nodes.every((n) => n.mask)) return null;
  const type = common(nodes, (n) => n.mask!);
  return (
    <Section title="Mask" actions={<IconButton label="Remove mask" icon={<IconMinus />} size="sm" onClick={() => void exec("node.setMask", { ids, mask: "none" })} />}>
      <div className="prop-row">
        <span className="prop-label">Type</span>
        <Select<MaskType | "">
          ariaLabel="Mask type"
          value={type === "mixed" ? "" : type}
          onChange={(v) => v && void exec("node.setMask", { ids, mask: v })}
          options={[...(type === "mixed" ? [{ value: "" as const, label: "Mixed", disabled: true }] : []), ...MASK_TYPES]}
        />
      </div>
    </Section>
  );
}

/** Polygon corner count; star point count and inner radius ratio (Figma's Count / Ratio). */
export function PolygonSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const allStars = nodes.every((n) => n.kind === "star");
  const count = common(nodes, (n) => n.polygon?.pointCount ?? (n.kind === "star" ? 5 : 3));
  const ratio = common(nodes, (n) => Math.round((n.polygon?.innerRadius ?? STAR_INNER_RADIUS) * 1000) / 10);
  return (
    <Section title={allStars ? "Star" : "Polygon"}>
      <div className="grid2">
        <NumberInput
          ariaLabel={allStars ? "Point count" : "Corner count"}
          label={allStars ? <IconStar /> : <IconTriangle />}
          value={asNumber(count)}
          min={POLYGON_POINTS_MIN}
          max={POLYGON_POINTS_MAX}
          precision={0}
          {...numberBinding(ids, (n, v) => ({ polygon: { ...(n.polygon ?? { pointCount: 3 }), pointCount: Math.round(v) } }), (v) => ({ command: "shape.setPolygon", args: { ids, pointCount: Math.round(v) } }))}
        />
        {allStars ? (
          <NumberInput
            ariaLabel="Inner radius ratio"
            label={<IconPercent />}
            value={asNumber(ratio)}
            min={1}
            max={100}
            precision={1}
            suffix="%"
            {...numberBinding(ids, (n, v) => ({ polygon: { ...(n.polygon ?? { pointCount: 5 }), innerRadius: v / 100 } }), (v) => ({ command: "shape.setPolygon", args: { ids, innerRadius: v / 100 } }))}
          />
        ) : null}
      </div>
    </Section>
  );
}

const BLEND_GROUPS: { value: BlendMode; label: string }[][] = [
  [{ value: "normal", label: "Normal" }],
  [{ value: "darken", label: "Darken" }, { value: "multiply", label: "Multiply" }, { value: "colorBurn", label: "Color burn" }],
  [{ value: "lighten", label: "Lighten" }, { value: "screen", label: "Screen" }, { value: "colorDodge", label: "Color dodge" }],
  [{ value: "overlay", label: "Overlay" }, { value: "softLight", label: "Soft light" }, { value: "hardLight", label: "Hard light" }],
  [{ value: "difference", label: "Difference" }, { value: "exclusion", label: "Exclusion" }],
  [{ value: "hue", label: "Hue" }, { value: "saturation", label: "Saturation" }, { value: "color", label: "Color" }, { value: "luminosity", label: "Luminosity" }],
];
const BLEND_LABEL = Object.fromEntries(BLEND_GROUPS.flat().map((b) => [b.value, b.label])) as Record<BlendMode, string>;

/**
 * Figma's "Ignore auto layout" (formerly "Absolute position"): a layer in auto layout keeps its own
 * place (then follows its constraints). Pressed state = aria-pressed.
 */
export function AbsoluteToggle({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const inFlow = useDoc((s) => ids.map((id) => {
    const n = s.doc?.get(id);
    return !!n && !!s.doc && !!flowParent(s.doc, n);
  }), sameItems);
  if (!nodes.length || !inFlow.every(Boolean)) return null;
  const on = nodes.every((n) => n.layout?.absolute);
  return (
    <IconButton
      label="Ignore auto layout"
      icon={<IconPin />}
      size="sm"
      active={on}
      aria-pressed={on}
      onClick={() => void run({ command: "node.setLayout", args: { ids, absolute: !on } })}
    />
  );
}

/** Layer blend mode (Figma: Appearance ▸ blend). Hovering a mode previews it on the canvas. */
export function BlendMenu({ ids }: { ids: NodeId[] }) {
  // The committed modes (not the hover preview), so the check mark stays on the current one.
  const modes = useDoc((s) => ids.map((id) => s.doc?.get(id)?.blendMode ?? "normal"), sameItems);
  const mode: BlendMode | "mixed" = modes.every((m) => m === modes[0]) ? (modes[0] ?? "normal") : "mixed";
  const label = mode === "mixed" ? "Mixed" : BLEND_LABEL[mode];
  const preview = (m: BlendMode) => previewNodes(ids, () => ({ blendMode: m === "normal" ? undefined : m }));
  // Picking a mode keeps its preview until the change lands (no flash back); closing otherwise reverts.
  const picked = useRef(false);
  return (
    <Menu
      onOpenChange={(open) => {
        if (open) picked.current = false;
        else if (!picked.current) usePreview.getState().clear(ids);
      }}
    >
      <MenuTrigger asChild>
        <button type="button" className="blend-trigger" data-active={mode !== "normal" || undefined} aria-label={`Blend mode: ${label}`} title="Blend mode">
          <IconBlend />
          {mode !== "normal" ? <span className="u-truncate">{label}</span> : null}
        </button>
      </MenuTrigger>
      <MenuContent align="end" className="blend-menu">
        <MenuRadioGroup value={mode === "mixed" ? "" : mode} onValueChange={(v) => {
            picked.current = true;
            preview(v as BlendMode);
            void run({ command: "node.setBlendMode", args: { ids, mode: v } }, { clear: ids });
          }}
        >
          {BLEND_GROUPS.map((group, i) => (
            <Fragment key={i}>
              {i ? <MenuSeparator /> : null}
              {group.map((b) => (
                <MenuRadioItem key={b.value} value={b.value} onPointerEnter={() => preview(b.value)} onFocus={() => preview(b.value)}>
                  {b.label}
                </MenuRadioItem>
              ))}
            </Fragment>
          ))}
        </MenuRadioGroup>
      </MenuContent>
    </Menu>
  );
}
