import { overlayMetrics } from "@vangogh/ui";
import type { DocMirror, Node, NodeId } from "@vangogh/engine";
import { Button, IconButton, Input, Popover, PopoverContent, PopoverTrigger } from "@vangogh/ui";
import { IconArrowLeft, IconBinding, IconEffect, IconPlus } from "@vangogh/ui/icons";
import { useMemo, useState } from "react";
import { inOneStep, run, runAsOneStep } from "../doc/actions";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { PickerList, type PickerItem } from "./PickerList";
import { SLOT_TYPE, STYLE_GROUPS, slotFits, styleSwatch, stylesOf, textStyleDetail, type StyleSlot } from "./styles";
import { variableItems } from "./VariablePicker";
import { activeModes, bindableField, groupKey, leafOf } from "./variables";

/*
 * Figma's "Apply styles and variables" picker (the four dots on Fill, Stroke, Text, Effects and
 * Layout guide): the file's styles of that kind (round swatches) and, for fills and strokes, the
 * colour variables their scope offers (square swatches). Picking a style links the layers to it
 * (`style.apply`); a variable makes the list one solid paint bound to it. "+" creates a style
 * from the selection's current values (name with / groups, description) and links the layers —
 * one undo step.
 */

export function StylePreview({ style }: { style: Node }) {
  const type = style.style?.styleType;
  if (type === "fill") return <span className="style-swatch" style={{ background: styleSwatch(style) }} aria-hidden />;
  if (type === "text") return <span className="style-glyph style-glyph--text" aria-hidden>Ag</span>;
  if (type === "effect") return <IconEffect className="var-glyph" aria-hidden />;
  return <span className="style-glyph style-glyph--grid" aria-hidden />;
}

function styleItems(doc: DocMirror, slot: StyleSlot): PickerItem[] {
  return stylesOf(doc, SLOT_TYPE[slot]).map((s) => ({
    id: s.id,
    label: leafOf(s.name),
    search: s.name,
    section: "Local styles",
    group: groupKey(s.name),
    preview: <StylePreview style={s} />,
    detail: s.style?.styleType === "text" ? textStyleDetail(s) : undefined,
    title: [s.name, s.style?.description].filter(Boolean).join("\n"),
  }));
}

const SOLID_WHITE = { type: "solid" as const, color: { r: 1, g: 1, b: 1, a: 1 }, opacity: 1, visible: true };

/** Link `ids` (those that can take it) to `style` in `slot`. */
function applyStyle(nodes: readonly Node[], slot: StyleSlot, style: NodeId) {
  const ids = nodes.filter((n) => slotFits(n, slot)).map((n) => n.id);
  if (!ids.length) return;
  return run({ command: "style.apply", args: { ids, style, ...(slot === "stroke" ? { slot: "stroke" } : {}) } });
}

/** Create a style of `slot`'s kind from the first layer's values, linking every layer to it. One undo step. */
async function createStyleFrom(nodes: readonly Node[], slot: StyleSlot, name: string, description: string): Promise<NodeId | null> {
  const fit = nodes.filter((n) => slotFits(n, slot));
  if (!fit.length) return null;
  return inOneStep(async (group) => {
    const made = await run(
      { command: "style.create", args: { type: SLOT_TYPE[slot], name, description, from: fit[0]!.id, ...(slot === "stroke" ? { source: "strokes" } : {}) } },
      { undoGroup: group },
    );
    const id = made?.select?.[0] ?? null;
    if (id && fit.length > 1) await run({ command: "style.apply", args: { ids: fit.slice(1).map((n) => n.id), style: id, ...(slot === "stroke" ? { slot: "stroke" } : {}) } }, { undoGroup: group });
    return id;
  });
}

export function LibraryButton({ slot, nodes, label }: { slot: StyleSlot; nodes: readonly Node[]; label?: string }) {
  const [open, setOpen] = useState(false);
  const fits = nodes.some((n) => slotFits(n, slot));
  if (!nodes.length || !fits) return null;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <IconButton label={label ?? "Apply styles and variables"} icon={<IconBinding />} size="sm" active={open} />
      </PopoverTrigger>
      <PopoverContent className="vpick-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        <LibraryPicker slot={slot} nodes={nodes} onClose={() => setOpen(false)} />
      </PopoverContent>
    </Popover>
  );
}

const TITLE: Record<StyleSlot, string> = { fill: "Fill", stroke: "Stroke", text: "Text styles", effect: "Effect styles", grid: "Layout guide styles" };

function LibraryPicker({ slot, nodes, onClose }: { slot: StyleSlot; nodes: readonly Node[]; onClose: () => void }) {
  const version = useDoc((s) => s.version);
  const doc = useDoc((s) => s.doc);
  const [creating, setCreating] = useState(false);
  const ids = nodes.map((n) => n.id);
  const list = slot === "fill" ? "fills" : slot === "stroke" ? "strokes" : null;
  const field = list && nodes[0] ? bindableField(nodes[0].kind, `${list}.0.color`) : null;
  const items = useMemo(() => {
    if (!doc) return [];
    const styles = styleItems(doc, slot);
    const vars = field ? variableItems(doc, "color", field, activeModes(doc, ids[0] ?? null)) : [];
    return [...styles, ...vars];
  }, [doc, version, slot, field]); // eslint-disable-line react-hooks/exhaustive-deps
  const linked = nodes.every((n) => n.styles?.[slot] === nodes[0]!.styles?.[slot]) ? (nodes[0]!.styles?.[slot] ?? null) : null;
  const boundVar = list && nodes.every((n) => n[list].length === 1) ? (nodes[0]!.boundVariables?.[`${list}.0.color`] ?? null) : null;

  const pick = (id: NodeId) => {
    onClose();
    const d = docSnapshot().doc;
    if (d?.get(id)?.kind === "style") void applyStyle(nodes, slot, id);
    else if (list) {
      const paints = nodes[0]![list];
      const keep = nodes.every((n) => JSON.stringify(n[list]) === JSON.stringify(paints)) && paints.length === 1 && paints[0]!.type === "solid";
      void runAsOneStep([keep ? null : { command: "node.setPaints", args: { ids, list, paints: [SOLID_WHITE] } }, { command: "variable.bind", args: { ids, path: `${list}.0.color`, variable: id } }]);
    }
  };
  const noun = STYLE_GROUPS.find((g) => g.type === SLOT_TYPE[slot])!.noun;
  return (
    <PickerList
      title={creating ? `Create ${noun}` : TITLE[slot]}
      items={items}
      current={linked ?? boundVar}
      empty={field ? "No styles or variables yet. Create a style with +." : "No styles yet. Create one with +."}
      onPick={pick}
      onClose={onClose}
      actions={
        creating ? (
          <IconButton label="Back" icon={<IconArrowLeft />} size="sm" className="vpick__head-btn" onClick={() => setCreating(false)} />
        ) : (
          <IconButton label="Create style" icon={<IconPlus />} size="sm" className="vpick__head-btn" onClick={() => setCreating(true)} />
        )
      }
    >
      {creating ? (
        <CreateStyleForm
          noun={noun}
          onCreate={(name, description) => {
            onClose();
            void createStyleFrom(nodes, slot, name, description);
          }}
        />
      ) : undefined}
    </PickerList>
  );
}

function CreateStyleForm({ noun, onCreate }: { noun: string; onCreate: (name: string, description: string) => void }) {
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const ok = name.trim().length > 0 && !name.split("/").some((s) => !s.trim());
  return (
    <form
      className="style-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (ok) onCreate(name.trim(), description.trim());
      }}
    >
      <label className="vedit__label" htmlFor="style-name">
        Name
      </label>
      <Input id="style-name" autoFocus placeholder="Brand/Primary" value={name} onChange={(e) => setName(e.target.value)} aria-label="Style name" />
      <label className="vedit__label" htmlFor="style-desc">
        Description
      </label>
      <textarea id="style-desc" className="vedit__textarea" rows={2} placeholder="What it's for" value={description} onChange={(e) => setDescription(e.target.value)} aria-label="Style description" />
      <p className="vedit__note">From the selection's current values; it links to the new {noun}.</p>
      <Button type="submit" variant="primary" size="sm" disabled={!ok}>
        Create style
      </Button>
    </form>
  );
}
