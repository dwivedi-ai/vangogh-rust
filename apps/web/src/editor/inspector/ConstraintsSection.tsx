import type { Constraint, Node, NodeId } from "@vangogh/engine";
import { Select } from "@vangogh/ui";
import { run } from "../doc/actions";
import { constrainable, constraintFromWidget, DEFAULT_CONSTRAINTS, H_CONSTRAINTS, same, V_CONSTRAINTS } from "../doc/layout";
import { docSnapshot, sameItems, useDoc } from "../doc/useFileSync";

/*
 * Design ▸ Position ▸ Constraints (Figma; TODO P4.1, UF2.26 P22): how layers follow their frame
 * when it is resized (by hand, or when a screen switches device — P4.9). Shown for layers in frames
 * without auto layout and for absolute layers. The widget: click an edge to pin it, Shift-click to add the opposite
 * edge (= stretch), click the middle lines for center. Hold ⌘/Ctrl while resizing a frame to
 * ignore its children's constraints.
 */

function set(ids: readonly NodeId[], axis: "horizontal" | "vertical", value: Constraint) {
  void run({ command: "node.setConstraints", args: { ids: [...ids], [axis]: value } });
}

function Widget({ h, v, ids }: { h: Constraint | "mixed"; v: Constraint | "mixed"; ids: NodeId[] }) {
  const on = (c: Constraint | "mixed", edge: "min" | "max" | "center") => c !== "mixed" && (c === edge || (c === "stretch" && edge !== "center"));
  const click = (axis: "horizontal" | "vertical", edge: "min" | "max" | "center", shift: boolean) => {
    const cur = axis === "horizontal" ? h : v;
    set(ids, axis, constraintFromWidget(cur === "mixed" ? "min" : cur, edge, shift));
  };
  const bar = (axis: "horizontal" | "vertical", edge: "min" | "max" | "center", cls: string, label: string) => (
    <button
      type="button"
      className={`cons-w__bar ${cls}`}
      aria-label={label}
      aria-pressed={on(axis === "horizontal" ? h : v, edge)}
      data-on={on(axis === "horizontal" ? h : v, edge) || undefined}
      title={`${label} (Shift-click for both sides)`}
      onClick={(e) => click(axis, edge, e.shiftKey)}
    />
  );
  return (
    <div className="cons-w" role="group" aria-label="Constraints">
      {bar("vertical", "min", "cons-w__bar--top", "Top")}
      {bar("vertical", "max", "cons-w__bar--bottom", "Bottom")}
      {bar("horizontal", "min", "cons-w__bar--left", "Left")}
      {bar("horizontal", "max", "cons-w__bar--right", "Right")}
      <div className="cons-w__inner">
        {bar("horizontal", "center", "cons-w__bar--hcenter", "Horizontal center")}
        {bar("vertical", "center", "cons-w__bar--vcenter", "Vertical center")}
      </div>
    </div>
  );
}

/** The Constraints block inside the Position section; nothing when the selection has none. */
export function ConstraintsControls({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  // Re-render when the parent gains or loses auto layout.
  const applies = useDoc((s) => ids.map((id) => {
    const n = s.doc?.get(id);
    return !!n && !!s.doc && constrainable(s.doc, n);
  }), sameItems);
  if (!nodes.length || !applies.every(Boolean) || !docSnapshot().doc) return null;
  const h = same(nodes, (n) => (n.constraints ?? DEFAULT_CONSTRAINTS).horizontal);
  const v = same(nodes, (n) => (n.constraints ?? DEFAULT_CONSTRAINTS).vertical);
  return (
    <div className="pos-block">
      <span className="pos-block__label">Constraints</span>
      <div className="cons">
        <Widget h={h} v={v} ids={ids} />
        <div className="cons__selects">
          <Select<Constraint | "">
            ariaLabel="Horizontal constraint"
            value={h === "mixed" ? "" : h}
            options={[...(h === "mixed" ? [{ value: "" as const, label: "Mixed" }] : []), ...H_CONSTRAINTS]}
            onChange={(c) => c && set(ids, "horizontal", c)}
          />
          <Select<Constraint | "">
            ariaLabel="Vertical constraint"
            value={v === "mixed" ? "" : v}
            options={[...(v === "mixed" ? [{ value: "" as const, label: "Mixed" }] : []), ...V_CONSTRAINTS]}
            onChange={(c) => c && set(ids, "vertical", c)}
          />
        </div>
      </div>
    </div>
  );
}
