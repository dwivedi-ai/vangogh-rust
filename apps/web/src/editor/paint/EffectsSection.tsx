import { overlayMetrics } from "@vangogh/ui";
import type { Effect, Node, NodeId } from "@vangogh/engine";
import { IconButton, NumberInput, Popover, PopoverAnchor, PopoverContent, PopoverTrigger, Section, Select } from "@vangogh/ui";
import { IconBlur, IconClose, IconHidden, IconMinus, IconPlus, IconShadow, IconVisible } from "@vangogh/ui/icons";
import { useState } from "react";
import { previewNodes, run } from "../doc/actions";
import { isKnownEffect } from "../doc/effects";
import { usePreview } from "../doc/preview";
import { docSnapshot } from "../doc/useFileSync";
import { paintColor } from "./color";
import { PaintRow } from "./PaintRows";
import { useListGeneration } from "../../lib/listGeneration";
import { LibraryButton } from "../designSystem/LibraryPicker";
import { StyleRow } from "../designSystem/StyleRow";
import { linkedStyle } from "../designSystem/styles";

/*
 * Effects (P3.5): drop and inner shadows, layer and background blur — Figma's Effects section.
 * Each row: settings (opens the parameters), type, show/hide, remove; + adds a drop shadow on top.
 * Everything commits through `node.setEffects` (one undo step); scrubbing previews.
 */

type EffectType = Effect["type"];

const TYPE_OPTIONS: { value: EffectType; label: string }[] = [
  { value: "dropShadow", label: "Drop shadow" },
  { value: "innerShadow", label: "Inner shadow" },
  { value: "layerBlur", label: "Layer blur" },
  { value: "backgroundBlur", label: "Background blur" },
];

export const DEFAULT_SHADOW: Effect = { type: "dropShadow", color: { r: 0, g: 0, b: 0, a: 0.25 }, x: 0, y: 4, blur: 4, spread: 0, visible: true };

/** The same effect as another type, keeping what carries over (Figma keeps the numbers). */
export function retype(e: Effect, type: EffectType): Effect {
  if (e.type === type) return e;
  const blur = e.blur;
  if (type === "layerBlur" || type === "backgroundBlur") return { type, blur: blur || 4, visible: e.visible };
  if (e.type === "dropShadow" || e.type === "innerShadow") return { ...e, type } as Effect;
  return { ...DEFAULT_SHADOW, type, blur, visible: e.visible } as Effect;
}

const effectsKey = (n: Node) => JSON.stringify(n.effects ?? []);

/**
 * Whether a drop shadow could show through the layers (Figma shows "Show behind transparent
 * areas" then): no fill but a stroke, or no fully opaque fill.
 */
function showsThrough(ids: readonly NodeId[]): boolean {
  const doc = docSnapshot().doc;
  return ids.some((id) => {
    const n = doc?.get(id);
    if (!n) return false;
    const fills = n.fills.filter((p) => p.visible);
    const opaque = fills.some((p) => p.opacity >= 1 && (p.type === "solid" ? p.color.a >= 1 : p.type === "gradient" ? p.stops.every((s) => s.color.a >= 1) : false));
    return !opaque;
  });
}

function EffectRow({ effect, ids, onChange, onRemove }: { effect: Effect; ids: NodeId[]; onChange: (e: Effect, final: boolean) => void; onRemove: () => void }) {
  const [open, setOpen] = useState(false);
  const shadow = effect.type === "dropShadow" || effect.type === "innerShadow";
  const label = TYPE_OPTIONS.find((o) => o.value === effect.type)!.label;
  // Scrubbing a number previews the whole list with that value; release commits.
  const field = (key: "x" | "y" | "blur" | "spread", name: string, min?: number) => {
    const value = (effect as Record<string, unknown>)[key] as number;
    return (
      <NumberInput
        ariaLabel={`${label} ${name.toLowerCase()}`}
        label={name.length === 1 ? name : ""}
        value={value}
        min={min}
        onPreview={(v) => (v === null ? usePreview.getState().clear(ids) : onChange({ ...effect, [key]: v } as Effect, false))}
        onChange={(v) => onChange({ ...effect, [key]: v } as Effect, true)}
      />
    );
  };
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <div className="fx-row" data-hidden={!effect.visible || undefined}>
          <PopoverTrigger asChild>
            <IconButton label={`${label} settings`} icon={shadow ? <IconShadow /> : <IconBlur />} size="sm" tooltip={false} active={open} />
          </PopoverTrigger>
          <Select<EffectType> ariaLabel="Effect type" variant="ghost" className="fx-row__type" value={effect.type} onChange={(t) => onChange(retype(effect, t), true)} options={TYPE_OPTIONS} />
          <IconButton
            label={effect.visible ? `Hide ${label.toLowerCase()}` : `Show ${label.toLowerCase()}`}
            icon={effect.visible ? <IconVisible /> : <IconHidden />}
            size="sm"
            tooltip={false}
            onClick={() => onChange({ ...effect, visible: !effect.visible }, true)}
          />
          <IconButton label={`Remove ${label.toLowerCase()}`} icon={<IconMinus />} size="sm" tooltip={false} onClick={onRemove} />
          <PopoverContent className="fx-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
            <div className="fx-pop__head">
              <span className="fx-pop__title">{label}</span>
              <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} onClick={() => setOpen(false)} />
            </div>
            <div className="fx-pop__body">
              {shadow ? (
                <>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Position</span>
                    <div className="grid2">
                      {field("x", "X")}
                      {field("y", "Y")}
                    </div>
                  </div>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Blur</span>
                    {field("blur", "Blur", 0)}
                  </div>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Spread</span>
                    {field("spread", "Spread")}
                  </div>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Color</span>
                    <PaintRow
                      label="Shadow color"
                      paint={{ type: "solid", color: effect.color, opacity: 1, visible: true }}
                      solidOnly
                      onChange={(p, final) => onChange({ ...effect, color: { ...paintColor(p), a: paintColor(p).a * p.opacity } }, final)}
                    />
                  </div>
                  {effect.type === "dropShadow" && showsThrough(ids) ? (
                    // Figma offers it when the layer has see-through parts (CAT.2).
                    <label className="fx-pop__check">
                      <input
                        type="checkbox"
                        checked={!!effect.showShadowBehindNode}
                        onChange={(e) => onChange({ ...effect, showShadowBehindNode: e.currentTarget.checked || undefined }, true)}
                      />
                      Show behind transparent areas
                    </label>
                  ) : null}
                </>
              ) : (
                <div className="fx-pop__row">
                  <span className="fx-pop__label">Blur</span>
                  {field("blur", "Blur", 0)}
                </div>
              )}
              {effect.type === "backgroundBlur" ? <p className="list-note">Blurs what's behind the layer, seen through its fill: give the fill some transparency.</p> : null}
            </div>
          </PopoverContent>
        </div>
      </PopoverAnchor>
    </Popover>
  );
}

export function EffectsSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const mixed = new Set(nodes.map(effectsKey)).size > 1;
  const effects = mixed ? [] : (nodes[0]!.effects ?? []);
  const rows = [...effects].reverse();
  // Rows remount (closing an open settings popover) when the list changes under them (H1 U19).
  const gen = useListGeneration(effects);
  const at = (row: number) => effects.length - 1 - row;

  const commit = (next: Effect[]) => void run({ command: "node.setEffects", args: { ids, effects: next } }, { clear: ids });
  const change = (next: Effect[], final: boolean) => (final ? commit(next) : previewNodes(ids, () => ({ effects: next })));

  return (
    <Section
      title="Effects"
      actions={
        <>
          <LibraryButton slot="effect" nodes={nodes} />
          <IconButton label="Add effect" icon={<IconPlus />} size="sm" tooltip={false} onClick={() => commit([...effects, DEFAULT_SHADOW])} />
        </>
      }
    >
      {linkedStyle(nodes, "effect") ? (
        <StyleRow nodes={nodes} slot="effect" />
      ) : mixed ? (
        <p className="prop-note">Mixed — add an effect to replace them all.</p>
      ) : rows.length ? (
        <div className="fx-rows">
          {rows.map((e, row) =>
            // An effect this build doesn't know (newer server) keeps its place in the list but has no row.
            !isKnownEffect(e) ? null : (
            <EffectRow
              key={`${gen}:${row}`}
              effect={e}
              ids={ids}
              onChange={(next, final) => change(effects.map((q, i) => (i === at(row) ? next : q)), final)}
              onRemove={() => commit(effects.filter((_, i) => i !== at(row)))}
            />
          ))}
        </div>
      ) : null}
    </Section>
  );
}
