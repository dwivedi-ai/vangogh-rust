import { overlayMetrics } from "@vangogh/ui";
import { Bindable } from "../designSystem/binding";
import { frameLike } from "../doc/kinds";
import type { Node, NodeId, StrokeAlign, StrokeCap, StrokeJoin, StrokeWeights } from "@vangogh/engine";
import { IconButton, Menu, MenuContent, MenuRadioGroup, MenuRadioItem, MenuTrigger, NumberInput, Popover, PopoverAnchor, PopoverClose, PopoverContent, PopoverTrigger, Select, type NumberValue } from "@vangogh/ui";
import { IconAdjust, IconClose, IconStrokeAll, IconStrokeBottom, IconStrokeCustom, IconStrokeLeft, IconStrokeRight, IconStrokeTop, IconStrokeWeight } from "@vangogh/ui/icons";
import { useEffect, useState } from "react";
import { exec, numberBinding } from "../doc/actions";
import { strokeAlignOf } from "../doc/geometry";

/*
 * Stroke weight, position and style (P3.7): Weight · Inside/Center/Outside, and a settings popover
 * for dashes, joins and caps — Figma's stroke settings. One `node.setStrokeStyle` per change.
 */

const ALIGN_OPTIONS: { value: StrokeAlign; label: string }[] = [
  { value: "inside", label: "Inside" },
  { value: "center", label: "Center" },
  { value: "outside", label: "Outside" },
];
const JOIN_OPTIONS: { value: StrokeJoin; label: string }[] = [
  { value: "miter", label: "Miter" },
  { value: "round", label: "Round" },
  { value: "bevel", label: "Bevel" },
];
const CAP_OPTIONS: { value: StrokeCap; label: string }[] = [
  { value: "none", label: "None" },
  { value: "round", label: "Round" },
  { value: "square", label: "Square" },
];

/** One value if every node agrees, else "mixed". */
function same<T>(nodes: Node[], get: (n: Node) => T): T | "mixed" {
  const first = JSON.stringify(get(nodes[0]!));
  return nodes.every((n) => JSON.stringify(get(n)) === first) ? get(nodes[0]!) : "mixed";
}

type Side = "top" | "right" | "bottom" | "left";
type SidesMode = "all" | Side | "custom";
const SIDES: Side[] = ["top", "right", "bottom", "left"];
const SIDE_MODES: { value: SidesMode; label: string; icon: React.ReactNode }[] = [
  { value: "all", label: "All", icon: <IconStrokeAll /> },
  { value: "top", label: "Top", icon: <IconStrokeTop /> },
  { value: "bottom", label: "Bottom", icon: <IconStrokeBottom /> },
  { value: "left", label: "Left", icon: <IconStrokeLeft /> },
  { value: "right", label: "Right", icon: <IconStrokeRight /> },
  { value: "custom", label: "Custom", icon: <IconStrokeCustom /> },
];

/** Which sides a layer's strokes are on (Figma's stroke sides menu). */
export function sidesMode(w: StrokeWeights | undefined): SidesMode {
  if (!w) return "all";
  const on = SIDES.filter((s) => w[s] > 0);
  return on.length === 1 ? on[0]! : "custom";
}

/** Weights [top, right, bottom, left] for a sides mode at `weight`. */
export function sidesWeights(mode: SidesMode, weight: number, current?: StrokeWeights): number[] {
  if (mode === "all") return [];
  if (mode === "custom") return SIDES.map((s) => current?.[s] ?? weight);
  return SIDES.map((s) => (s === mode ? weight : 0));
}

export function StrokeSettings({ nodes, ids, weight }: { nodes: Node[]; ids: NodeId[]; weight: NumberValue }) {
  const lines = nodes.every((n) => n.kind === "line");
  const align = same(nodes, strokeAlignOf);
  const dashes = same(nodes, (n) => n.strokeStyle?.dashes ?? []);
  const join = same(nodes, (n) => n.strokeStyle?.join ?? "miter");
  const cap = same(nodes, (n) => n.strokeStyle?.cap ?? "none");
  const set = (args: Record<string, unknown>) => void exec("node.setStrokeStyle", { ids, ...args });
  const dashed = dashes !== "mixed" && dashes.length > 0;
  const dash = dashed ? dashes[0]! : 4;
  const gap = dashed ? (dashes[1] ?? dashes[0]!) : 4;
  // Per-side strokes: rectangles and frames only.
  const boxes = nodes.every((n) => n.kind === "rectangle" || frameLike(n));
  const weights = same(nodes, (n) => n.strokeStyle?.weights);
  const stored = weights === "mixed" ? "custom" : sidesMode(weights);
  // "Custom" may store as one side or one weight; keep showing the four fields once chosen.
  const [customOpen, setCustomOpen] = useState(false);
  const key = ids.join(",");
  useEffect(() => setCustomOpen(false), [key]);
  const mode: SidesMode = customOpen ? "custom" : stored;
  const base = weight === "mixed" ? 1 : weight || 1;
  const current = weights === "mixed" ? undefined : weights;
  const sidesDiffer = weight === "mixed" || (mode === "custom" && !!current && !SIDES.every((k) => current[k] === current.top));
  const sideValue = (s: Side): NumberValue => (current ? current[s] : weight);
  const setSide = (s: Side, v: number) => set({ weights: SIDES.map((k) => (k === s ? v : current ? current[k] : base)) });
  const weightBinding =
    mode === "all"
      ? numberBinding(ids, (_n, v) => ({ strokeWeight: v }), (v) => ({ command: "node.setProperties", args: { ids, properties: { strokeWeight: v } } }), {
          // Mixed weights: ↑/↓, scrub and `+N` change each layer from its own (UF2.7b).
          read: (n) => n.strokeWeight,
          command: (some, v) => ({ command: "node.setProperties", args: { ids: some, properties: { strokeWeight: v } } }),
        })
      : { onChange: (v: number) => (mode === "custom" ? set({ weights: [v, v, v, v] }) : set({ weights: sidesWeights(mode, v) })) };

  return (
    <Popover>
      <PopoverAnchor asChild>
        <div className="prop-row prop-row--full">
          <div className="stroke-set">
            <Bindable nodes={nodes} path="strokeWeight">
            <NumberInput
              ariaLabel="Stroke weight"
              label={<IconStrokeWeight />}
              value={sidesDiffer ? "mixed" : weight}
              min={0}
              suffix={sidesDiffer ? undefined : "px"}
              {...weightBinding}
            />
            </Bindable>
            {lines ? null : (
              <Select<StrokeAlign>
                ariaLabel="Stroke position"
                className="stroke-set__align"
                value={align === "mixed" ? "inside" : align}
                onChange={(v) => set({ align: v })}
                options={ALIGN_OPTIONS}
              />
            )}
            {boxes ? (
              <Menu>
                <MenuTrigger asChild>
                  <IconButton label={`Stroke sides: ${SIDE_MODES.find((m) => m.value === mode)!.label}`} icon={SIDE_MODES.find((m) => m.value === mode)!.icon} size="sm" active={mode !== "all"} />
                </MenuTrigger>
                <MenuContent align="end">
                  <MenuRadioGroup
                    value={mode}
                    onValueChange={(v) => {
                      const m = v as SidesMode;
                      setCustomOpen(m === "custom");
                      if (m !== "custom" || !current) set({ weights: sidesWeights(m, base, current) });
                    }}
                  >
                    {SIDE_MODES.map((m) => (
                      <MenuRadioItem key={m.value} value={m.value}>
                        {m.label}
                      </MenuRadioItem>
                    ))}
                  </MenuRadioGroup>
                </MenuContent>
              </Menu>
            ) : null}
            <PopoverTrigger asChild>
              <IconButton label="Stroke settings" icon={<IconAdjust />} size="sm" />
            </PopoverTrigger>
            {/* Left of the panel, like the color picker (anchored to the whole row). */}
            <PopoverContent className="fx-pop" side="left" align="start" sideOffset={overlayMetrics.inspector}>
              <div className="fx-pop__head">
                <span className="fx-pop__title">Stroke settings</span>
                <PopoverClose asChild>
                  <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} />
                </PopoverClose>
              </div>
              <div className="fx-pop__body">
                <div className="fx-pop__row">
                  <span className="fx-pop__label">Style</span>
                  <Select<"solid" | "dashed">
                    ariaLabel="Stroke style"
                    value={dashed ? "dashed" : "solid"}
                    onChange={(v) => set({ dashes: v === "solid" ? [] : [4, 4] })}
                    options={[
                      { value: "solid", label: "Solid" },
                      { value: "dashed", label: "Dashed" },
                    ]}
                  />
                </div>
                {dashed ? (
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Dash</span>
                    <div className="grid2">
                      <NumberInput ariaLabel="Dash length" label="" value={dash} min={0} suffix="px" onChange={(v) => set({ dashes: [Math.max(0, v), gap] })} />
                      <NumberInput ariaLabel="Gap length" label="" value={gap} min={0} suffix="px" onChange={(v) => set({ dashes: [dash, Math.max(0, v)] })} />
                    </div>
                  </div>
                ) : null}
                <div className="fx-pop__row">
                  <span className="fx-pop__label">Join</span>
                  <Select<StrokeJoin> ariaLabel="Stroke join" value={join === "mixed" ? "miter" : join} onChange={(v) => set({ join: v })} options={JOIN_OPTIONS} />
                </div>
                <div className="fx-pop__row">
                  <span className="fx-pop__label">Cap</span>
                  <Select<StrokeCap> ariaLabel="Stroke cap" value={cap === "mixed" ? "none" : cap} onChange={(v) => set({ cap: v })} options={CAP_OPTIONS} />
                </div>
              </div>
            </PopoverContent>
          </div>
          {boxes && mode === "custom" ? (
            <div className="stroke-sides" role="group" aria-label="Stroke per side">
              {SIDES.map((k) => (
                <NumberInput key={k} ariaLabel={`${k[0]!.toUpperCase()}${k.slice(1)} stroke`} label={k[0]!.toUpperCase()} value={sideValue(k)} min={0} onChange={(v) => setSide(k, v)} />
              ))}
            </div>
          ) : null}
        </div>
      </PopoverAnchor>
    </Popover>
  );
}
