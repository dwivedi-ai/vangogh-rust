import type { Color, DocMirror, NodeId, VariableType } from "@vangogh/engine";
import { IconNumber, IconText, IconToggleOff } from "@vangogh/ui/icons";
import { useMemo } from "react";
import { colorToCss } from "../paint/color";
import { useDoc } from "../doc/useFileSync";
import { PickerList, type PickerItem } from "./PickerList";
import { collections, formatValue, groupKey, isColor, leafOf, offers, resolveValue, variablesOf, type BindableField } from "./variables";

/*
 * Figma's "Apply variable" picker (Libraries list): the variables of one type a field offers —
 * filtered by the field's scope — grouped by collection and slash group, searchable, with the
 * keyboard (↑/↓, Enter, Esc). Colour variables have square swatches (styles have round ones).
 * Used by bound fields and alias cells; the fill / stroke picker adds styles (LibraryPicker).
 */

interface VariablePickerProps {
  type: VariableType;
  /** The field being bound (its scope filters the list); omit for aliases (every variable of the type). */
  field?: BindableField | null;
  /** The variable bound now (highlighted, ticked). */
  current?: NodeId | null;
  /** Variables that can't be picked (an alias that would make a cycle), shown disabled. */
  disabled?: (id: NodeId) => boolean;
  /** Modes to show values in (the layer's); collection defaults otherwise. */
  modes?: Record<NodeId, NodeId>;
  onPick: (id: NodeId) => void;
  onClose: () => void;
  title?: string;
}

export function TypeGlyph({ type, color }: { type: VariableType; color?: Color | null }) {
  if (type === "color") return <span className="var-swatch" style={color ? { background: colorToCss(color) } : undefined} aria-hidden />;
  const Icon = type === "float" ? IconNumber : type === "string" ? IconText : IconToggleOff;
  return <Icon className="var-glyph" aria-hidden />;
}

/** The picker items for the variables of `type` that `field` offers. */
export function variableItems(doc: DocMirror, type: VariableType, field: BindableField | null | undefined, modes: Record<NodeId, NodeId>, disabled?: (id: NodeId) => boolean): PickerItem[] {
  const out: PickerItem[] = [];
  for (const c of collections(doc)) {
    for (const v of variablesOf(doc, c.id)) {
      if (v.variable!.resolvedType !== type) continue;
      if (field && !offers(field, v.variable!.scopes)) continue;
      const value = resolveValue(doc, v.id, modes);
      out.push({
        id: v.id,
        label: leafOf(v.name),
        search: `${c.name} ${v.name}`,
        section: c.name,
        group: groupKey(v.name),
        preview: <TypeGlyph type={type} color={isColor(value) ? value : null} />,
        detail: type === "color" ? undefined : formatValue(value),
        title: [v.name, v.variable!.description].filter(Boolean).join("\n"),
        disabled: disabled?.(v.id),
      });
    }
  }
  return out;
}

export function VariablePicker({ type, field, current, disabled, modes, onPick, onClose, title = "Apply variable" }: VariablePickerProps) {
  const version = useDoc((s) => s.version);
  const doc = useDoc((s) => s.doc);
  const items = useMemo(() => (doc ? variableItems(doc, type, field, modes ?? {}, disabled) : []), [doc, version, type, field, modes, disabled]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <PickerList
      title={title}
      items={items}
      current={current}
      empty={field ? "No variables can be applied here. Create one in Local variables, or check its scopes." : "No variables of this type yet."}
      onPick={onPick}
      onClose={onClose}
    />
  );
}
