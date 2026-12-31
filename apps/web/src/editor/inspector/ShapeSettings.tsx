import { overlayMetrics } from "@vangogh/ui";
import type { LineCap, Node, NodeId, VectorNetwork } from "@vangogh/engine";
import { Button, IconButton, NumberInput, Popover, PopoverContent, PopoverTrigger, Section, Select, type NumberValue } from "@vangogh/ui";
import { IconRadius, IconSquircle } from "@vangogh/ui/icons";
import { useVectorEdit } from "../canvas/vectorEditState";
import { exec, numberBinding, previewNodes, run, runAsOneStep } from "../doc/actions";
import { usePreview } from "../doc/preview";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { adjacency, networkOverride, shapeNetwork } from "../doc/vector";
import { useEditor } from "../store";

/*
 * Shape settings in the Design panel (WP-D): a line's or open path's start and end points
 * (P3.2b), corner smoothing beside the corner radius (P3.2c), and the corner radius of the points
 * selected in vector edit mode (P3.1b). Every change is one command (one undo step).
 */

/** Figma's end-point list (Stroke ▸ Start point / End point). */
const CAP_OPTIONS: { value: LineCap; label: string }[] = [
  { value: "none", label: "None" },
  { value: "arrow", label: "Line arrow" },
  { value: "triangleArrow", label: "Triangle arrow" },
  { value: "reversedTriangle", label: "Reversed triangle" },
  { value: "circleArrow", label: "Circle arrow" },
  { value: "diamondArrow", label: "Diamond arrow" },
  { value: "round", label: "Round" },
  { value: "square", label: "Square" },
];

/** A vector's two open ends (start = the earlier point), or null unless it has exactly two. */
function openEnds(net: VectorNetwork): [number, number] | null {
  const ends = adjacency(net).flatMap((segs, i) => (segs.length === 1 ? [i] : []));
  return ends.length === 2 ? [ends[0]!, ends[1]!] : null;
}

const same = <T,>(values: T[]): T | "mixed" => (values.every((v) => v === values[0]) ? values[0]! : "mixed");

/** Start / End point for lines and open paths with two ends (Figma shows these for exactly two endpoints). */
export function EndPointsSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const lines = nodes.every((n) => n.kind === "line");
  const paths = nodes.every((n) => n.kind === "vector" && n.vector && openEnds(n.vector));
  if (!nodes.length || !(lines || paths)) return null;
  const capOf = (n: Node, end: 0 | 1): LineCap => {
    if (n.kind === "line") return (end === 0 ? n.line?.startCap : n.line?.endCap) ?? "none";
    const e = openEnds(n.vector!)!;
    return n.vector!.vertices[e[end]]!.cap ?? "none";
  };
  const set = (end: 0 | 1, cap: LineCap) => {
    if (lines) {
      void exec("line.setCaps", end === 0 ? { ids, startCap: cap } : { ids, endCap: cap });
      return;
    }
    void runAsOneStep(
      nodes.map((n) => {
        const net = n.vector!;
        const v = openEnds(net)![end];
        const vertices = net.vertices.map((p, i) => (i === v ? { ...p, cap: cap === "none" ? undefined : cap } : p));
        return { command: "vector.setNetwork", args: { id: n.id, network: { ...net, vertices } } };
      }),
    );
  };
  const row = (end: 0 | 1, label: string, aria: string) => {
    const v = same(nodes.map((n) => capOf(n, end)));
    return (
      <div className="prop-row">
        <span className="prop-label">{label}</span>
        <Select<LineCap> ariaLabel={aria} value={v === "mixed" ? "none" : v} onChange={(c) => set(end, c)} options={CAP_OPTIONS} />
      </div>
    );
  };
  return (
    <Section title={lines ? "Line" : "End points"}>
      {row(0, "Start", lines ? "Line start" : "Start point")}
      {row(1, "End", lines ? "Line end" : "End point")}
    </Section>
  );
}

const pct = (v: number | "mixed"): NumberValue => (v === "mixed" ? "mixed" : Math.round(v * 100));

/** Corner smoothing (Figma's squircle slider, with the iOS preset at 60%) in a popover beside the radius. */
export function CornerSmoothing({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const value = same(nodes.map((n) => n.cornerSmoothing ?? 0));
  const commit = (v: number) => {
    previewNodes(ids, () => ({ cornerSmoothing: v > 0 ? v : undefined }));
    void run({ command: "node.setCornerSmoothing", args: { ids, smoothing: v } }, { clear: ids });
  };
  return (
    <Popover>
      <PopoverTrigger asChild>
        <IconButton label="Corner smoothing" icon={<IconSquircle />} size="sm" active={value !== 0} />
      </PopoverTrigger>
      <PopoverContent className="fx-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} aria-label="Corner smoothing">
        <div className="fx-pop__head">
          <span className="fx-pop__title">Corner smoothing</span>
          <Button size="sm" variant={value === 0.6 ? "primary" : "secondary"} onClick={() => commit(0.6)}>
            iOS
          </Button>
        </div>
        <div className="fx-pop__body smoothing-pop">
          <input
            type="range"
            aria-label="Corner smoothing slider"
            min={0}
            max={100}
            step={1}
            value={value === "mixed" ? 0 : Math.round(value * 100)}
            onInput={(e) => previewNodes(ids, () => ({ cornerSmoothing: Number(e.currentTarget.value) / 100 }))}
            onPointerUp={(e) => commit(Number(e.currentTarget.value) / 100)}
            onKeyUp={(e) => commit(Number(e.currentTarget.value) / 100)}
            onChange={() => {}}
          />
          <NumberInput
            ariaLabel="Corner smoothing"
            label={<IconSquircle />}
            value={pct(value)}
            min={0}
            max={100}
            precision={0}
            suffix="%"
            {...numberBinding(ids, (_n, v) => ({ cornerSmoothing: v / 100 }), (v) => ({ command: "node.setCornerSmoothing", args: { ids, smoothing: v / 100 } }))}
          />
        </div>
      </PopoverContent>
    </Popover>
  );
}

/** The corner radius of the points selected in vector edit mode (all points when none are). */
export function PointsSection() {
  const editing = useEditor((s) => s.editingVector);
  const node = useDoc((s) => (editing ? s.doc?.get(editing) : undefined));
  const sel = useVectorEdit((s) => s.sel);
  if (!editing || !node) return null;
  const net = shapeNetwork(node);
  const points = (sel.length ? sel : net.vertices.map((_, i) => i)).filter((i) => i < net.vertices.length);
  const radius = same(points.map((i) => net.vertices[i]!.cornerRadius ?? 0));
  const withRadius = (v: number): VectorNetwork => ({
    ...net,
    vertices: net.vertices.map((p, i) => (points.includes(i) ? { ...p, cornerRadius: v > 0 ? v : undefined } : p)),
  });
  return (
    <Section title={sel.length ? `${sel.length === 1 ? "Point" : `${sel.length} points`}` : "Points"}>
      <div className="grid2">
        <NumberInput
          ariaLabel="Point corner radius"
          label={<IconRadius />}
          value={radius === "mixed" ? "mixed" : Math.round(radius * 100) / 100}
          min={0}
          onPreview={(v) => {
            const n = docSnapshot().doc?.get(editing);
            if (v === null || !n) usePreview.getState().clear([editing]);
            else usePreview.getState().set({ [editing]: networkOverride(n, withRadius(v)) });
          }}
          onChange={(v) => {
            const n = docSnapshot().doc?.get(editing);
            if (n) usePreview.getState().set({ [editing]: networkOverride(n, withRadius(v)) });
            void run({ command: "vector.setNetwork", args: { id: editing, network: withRadius(v) } }, { clear: [editing] });
          }}
        />
      </div>
    </Section>
  );
}
