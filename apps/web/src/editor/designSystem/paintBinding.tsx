import type { Node, NodeId } from "@vangogh/engine";
import { useDoc } from "../doc/useFileSync";
import { unbindVariable } from "./binding";
import { leafOf } from "./variables";

/*
 * Colour variables on fills and strokes (Figma § 6/8; the picker is LibraryPicker): a bound paint
 * row shows the variable as a chip with Detach (the paint keeps its colour).
 */

/** The variable bound to paint `index`'s colour on every layer (or "mixed"), with Detach; undefined when unbound. */
export function paintBinding(nodes: readonly Node[], ids: readonly NodeId[], list: "fills" | "strokes", index: number): { variable: NodeId | "mixed"; onDetach: () => void } | undefined {
  const path = `${list}.${index}.color`;
  const bound = nodes.map((n) => n.boundVariables?.[path] ?? null);
  if (!bound.some((b) => b)) return undefined;
  const variable = bound.every((b) => b === bound[0]) ? bound[0]! : "mixed";
  return { variable, onDetach: () => void unbindVariable(ids, path) };
}

/** A bound variable's leaf name as a chip (full path on hover), following renames. */
export function VariableChipName({ variable }: { variable: NodeId | "mixed" }) {
  const name = useDoc((s) => (variable === "mixed" ? "Mixed" : (s.doc?.get(variable)?.name ?? "Missing variable")));
  return (
    <span className="var-chip u-truncate" title={variable === "mixed" ? "Different variables" : name}>
      {variable === "mixed" ? name : leafOf(name)}
    </span>
  );
}
