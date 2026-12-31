import { describe, expect, it } from "vitest";
import fixture from "../../../crates/vangogh-schema/tests/fixtures/design-system.json";
import { DocMirror, isFrameLike, isSceneKind } from "./doc";
import type { Document, Node, NodeKind } from "./generated";

// The document Rust's `vangogh-doc/tests/design_system.rs` builds (Phase 5 kinds and fields), read
// by the TS side: every kind is one the generated types know, and the mirror treats the
// `definitions` subtree as Rust does (not a page, not drawn).

const KINDS: Record<NodeKind, true> = {
  document: true,
  page: true,
  frame: true,
  group: true,
  rectangle: true,
  ellipse: true,
  text: true,
  line: true,
  polygon: true,
  star: true,
  vector: true,
  booleanOp: true,
  section: true,
  slice: true,
  definitions: true,
  variableCollection: true,
  variable: true,
  style: true,
  component: true,
  componentSet: true,
  instance: true,
};

const doc = fixture as unknown as Document;
const nodes = Object.values(doc.nodes) as Node[];
const ofKind = (k: NodeKind) => nodes.filter((n) => n.kind === k);

describe("design-system documents (shared with Rust)", () => {
  it("uses only kinds the generated types know", () => {
    for (const n of nodes) expect(KINDS[n.kind], n.kind).toBe(true);
  });

  it("keeps definitions out of the pages and the canvas", () => {
    const m = new DocMirror(doc);
    const defs = m.definitions();
    expect(defs).toBeDefined();
    expect(m.pages().every((p) => m.get(p)?.kind === "page")).toBe(true);
    expect(m.pages()).not.toContain(defs);
    expect(m.pages()).toBe(m.pages()); // memoized: stable for selectors
    for (const k of ["definitions", "variableCollection", "variable", "style"] as const) expect(isSceneKind(k)).toBe(false);
    expect(isFrameLike("instance") && isFrameLike("component") && !isFrameLike("group")).toBe(true);
  });

  it("reads Figma-shaped data blocks", () => {
    const v = ofKind("variable")[0]!.variable!;
    expect(["boolean", "float", "string", "color"]).toContain(v.resolvedType);
    expect(Object.keys(v.valuesByMode).length).toBeGreaterThan(0);
    const c = ofKind("variableCollection")[0]!.variableCollection!;
    expect(c.modes.map((m) => m.modeId)).toContain(c.defaultModeId);
    const inst = ofKind("instance")[0]!;
    expect(inst.instance?.componentId).toBe(ofKind("component")[0]!.id);
    const copies = nodes.filter((n) => n.parent === inst.id);
    expect(copies.every((n) => (n.instanceSource?.length ?? 0) > 0)).toBe(true);
    const bound = nodes.find((n) => n.boundVariables)!;
    expect(Object.keys(bound.boundVariables!)).toContain("fills.0.color");
  });
});
