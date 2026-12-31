import { overlayMetrics } from "@vangogh/ui";
import type { Effect, LayoutGrid, Node, NodeId, Paint, TypeStyle } from "@vangogh/engine";
import { IconButton, Input, NumberInput, Popover, PopoverAnchor, PopoverContent, useCommitField } from "@vangogh/ui";
import { IconAdjust, IconClose, IconUnlink } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import { run } from "../doc/actions";
import { useDoc } from "../doc/useFileSync";
import { PaintRow } from "../paint/PaintRow";
import { StylePreview } from "./LibraryPicker";
import { linkedStyle, textStyleDetail, type StyleSlot } from "./styles";
import { leafOf } from "./variables";

/*
 * A linked style in a property section (Figma: the field shows a chip with the style's swatch and
 * name). Hover shows Edit style (the adjust icon) and Detach style (the broken link: the layers
 * keep the values). Edit style opens the style itself — name, description and its values — and
 * every layer using it follows (`style.update`, one undo step per change).
 */

export function StyleRow({ nodes, slot }: { nodes: readonly Node[]; slot: StyleSlot }) {
  const linked = linkedStyle(nodes, slot);
  const style = useDoc((s) => (linked && linked !== "mixed" ? s.doc?.get(linked) : undefined));
  const [editing, setEditing] = useState(false);
  if (!linked) return null;
  const detach = () => void run({ command: "style.detach", args: { ids: nodes.map((n) => n.id), slots: [slot] } });
  return (
    <Popover open={editing} onOpenChange={setEditing}>
      <PopoverAnchor asChild>
        <div className="style-row" title={style ? [style.name, style.style?.description].filter(Boolean).join("\n") : "Different styles"}>
          {style ? <StylePreview style={style} /> : <span className="style-swatch" aria-hidden />}
          <span className="style-row__name u-truncate">{linked === "mixed" ? "Mixed styles" : style ? leafOf(style.name) : "Missing style"}</span>
          {style?.style?.styleType === "text" ? <span className="style-row__detail">{textStyleDetail(style)}</span> : null}
          {style ? <IconButton label="Edit style" icon={<IconAdjust />} size="sm" className="style-row__btn" tooltip={false} onClick={() => setEditing(true)} /> : null}
          <IconButton label="Detach style" icon={<IconUnlink />} size="sm" className="style-row__btn" tooltip={false} onClick={detach} />
        </div>
      </PopoverAnchor>
      <PopoverContent className="vedit-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        {style ? <EditStyle id={style.id} onClose={() => setEditing(false)} /> : null}
      </PopoverContent>
    </Popover>
  );
}

function TextCommit({ label, value, onCommit, multiline, placeholder }: { label: string; value: string; onCommit: (v: string) => void; multiline?: boolean; placeholder?: string }) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    const d = draft;
    setDraft(null);
    if (d !== null && d.trim() !== value) onCommit(d.trim());
  };
  const field = useCommitField({ commit, cancel: () => setDraft(null) });
  if (multiline)
    return (
      <textarea
        className="vedit__textarea"
        rows={2}
        aria-label={label}
        placeholder={placeholder}
        value={draft ?? value}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={field.onBlur}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            e.currentTarget.blur();
          }
        }}
      />
    );
  return <Input aria-label={label} placeholder={placeholder} value={draft ?? value} onChange={(e) => setDraft(e.target.value)} onBlur={field.onBlur} onKeyDown={(e) => (e.stopPropagation(), field.onKeyDown(e))} />;
}

/** Edit style: name, description, and the style's values. */
export function EditStyle({ id, onClose }: { id: NodeId; onClose: () => void }) {
  const style = useDoc((s) => s.doc?.get(id));
  const data = style?.style;
  if (!style || !data) return null;
  const update = (args: Record<string, unknown>, mergeKey?: string) => void run({ command: "style.update", args: { id, ...args } }, mergeKey ? { mergeKey } : {});
  let body: ReactNode = null;
  if (data.styleType === "fill" && data.paints) body = <FillValues paints={data.paints} onChange={(paints, key) => update({ paints }, key)} />;
  else if (data.styleType === "text" && data.text) body = <TextValues text={data.text} onChange={(text) => update({ text })} />;
  else if (data.styleType === "effect" && data.effects) body = <EffectValues effects={data.effects} onChange={(effects) => update({ effects })} />;
  else if (data.styleType === "grid" && data.layoutGrids) body = <GridValues grids={data.layoutGrids} onChange={(layoutGrids) => update({ layoutGrids })} />;
  return (
    <div className="vedit" role="dialog" aria-label="Edit style" onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), onClose())}>
      <div className="vedit__head">
        <span className="vedit__title">Edit style</span>
        <span className="vedit__type" />
        <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} onClick={onClose} />
      </div>
      <div className="vedit__body">
        <label className="vedit__label">Name</label>
        <TextCommit key={`n:${style.name}`} label="Style name" value={style.name} onCommit={(name) => name && void run({ command: "style.rename", args: { id, name } })} />
        <label className="vedit__label">Description</label>
        <TextCommit key={`d:${data.description ?? ""}`} label="Style description" value={data.description ?? ""} placeholder="What it's for" multiline onCommit={(description) => update({ description })} />
        <label className="vedit__label">Properties</label>
        {body}
      </div>
    </div>
  );
}

function FillValues({ paints, onChange }: { paints: Paint[]; onChange: (paints: Paint[], mergeKey?: string) => void }) {
  return (
    <div className="paint-rows">
      {[...paints].reverse().map((p, row) => {
        const at = paints.length - 1 - row;
        return <PaintRow key={row} label="Color" paint={p} onChange={(next, final, keys) => final && onChange(paints.map((q, i) => (i === at ? next : q)), keys ? "style-paint" : undefined)} />;
      })}
    </div>
  );
}

function TextValues({ text, onChange }: { text: TypeStyle; onChange: (t: TypeStyle) => void }) {
  const lh = text.lineHeight;
  const ls = text.letterSpacing;
  const pct = (l: typeof lh) => typeof l === "object" && l !== null;
  return (
    <div className="style-text">
      <TextCommit key={text.fontFamily} label="Font family" value={text.fontFamily} onCommit={(fontFamily) => fontFamily && onChange({ ...text, fontFamily })} />
      <div className="grid2">
        <NumberInput ariaLabel="Font weight" label="W" min={1} max={1000} precision={0} value={text.fontWeight} onChange={(fontWeight) => onChange({ ...text, fontWeight })} />
        <NumberInput ariaLabel="Font size" label="Aa" min={1} value={text.fontSize} onChange={(fontSize) => onChange({ ...text, fontSize })} />
        <NumberInput
          ariaLabel="Line height"
          label="LH"
          min={0}
          zeroLabel="Auto"
          suffix={pct(lh) ? "%" : undefined}
          value={lh === undefined ? 0 : typeof lh === "number" ? lh : lh.value}
          onChange={(v) => onChange({ ...text, lineHeight: v === 0 ? undefined : pct(lh) ? { value: v, unit: "percent" } : v })}
        />
        <NumberInput
          ariaLabel="Letter spacing"
          label="LS"
          step={0.1}
          suffix={pct(ls) ? "%" : undefined}
          value={typeof ls === "number" ? ls : ls.value}
          onChange={(v) => onChange({ ...text, letterSpacing: pct(ls) ? { value: v, unit: "percent" } : v })}
        />
      </div>
      <p className="vedit__note">{textStyleDetail({ style: { styleType: "text", text } } as Node)} · {text.fontFamily}</p>
    </div>
  );
}

function EffectValues({ effects, onChange }: { effects: Effect[]; onChange: (e: Effect[]) => void }) {
  return (
    <div className="style-fx">
      {effects.map((e, i) => {
        const set = (patch: Partial<Effect>) => onChange(effects.map((x, j) => (j === i ? ({ ...x, ...patch } as Effect) : x)));
        if (e.type !== "dropShadow" && e.type !== "innerShadow")
          return (
            <div key={i} className="grid2">
              <span className="prop-label">{e.type === "layerBlur" ? "Layer blur" : "Background blur"}</span>
              <NumberInput ariaLabel="Blur" label="B" min={0} value={e.blur} onChange={(blur) => set({ blur })} />
            </div>
          );
        return (
          <div key={i} className="style-fx__shadow">
            <span className="prop-label">{e.type === "dropShadow" ? "Drop shadow" : "Inner shadow"}</span>
            <div className="grid2">
              <NumberInput ariaLabel="X" label="X" value={e.x} onChange={(x) => set({ x })} />
              <NumberInput ariaLabel="Y" label="Y" value={e.y} onChange={(y) => set({ y })} />
              <NumberInput ariaLabel="Blur" label="B" min={0} value={e.blur} onChange={(blur) => set({ blur })} />
              <NumberInput ariaLabel="Spread" label="S" value={e.spread} onChange={(spread) => set({ spread })} />
            </div>
            <PaintRow
              label="Shadow"
              paint={{ type: "solid", color: e.color, opacity: 1, visible: true }}
              solidOnly
              onChange={(p, final) => final && p.type === "solid" && set({ color: { ...p.color, a: p.color.a * p.opacity } })}
            />
          </div>
        );
      })}
    </div>
  );
}

function GridValues({ grids, onChange }: { grids: LayoutGrid[]; onChange: (g: LayoutGrid[]) => void }) {
  return (
    <div className="style-fx">
      {grids.map((g, i) => {
        const set = (patch: Record<string, number>) => onChange(grids.map((x, j) => (j === i ? ({ ...x, ...patch } as LayoutGrid) : x)));
        const rec = g as unknown as Record<string, unknown>;
        return (
          <div key={i} className="grid2">
            {typeof rec.count === "number" ? <NumberInput ariaLabel="Count" label="#" min={1} precision={0} value={rec.count} onChange={(count) => set({ count })} /> : null}
            {typeof rec.size === "number" ? <NumberInput ariaLabel="Size" label="S" min={1} value={rec.size} onChange={(size) => set({ size })} /> : null}
            {typeof rec.gutter === "number" ? <NumberInput ariaLabel="Gutter" label="G" min={0} value={rec.gutter} onChange={(gutter) => set({ gutter })} /> : null}
            {typeof rec.margin === "number" ? <NumberInput ariaLabel="Margin" label="M" min={0} value={rec.margin} onChange={(margin) => set({ margin })} /> : null}
          </div>
        );
      })}
    </div>
  );
}
