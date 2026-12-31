import type { ArcData, LineCap, StrokeWeights, VectorNetwork } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-schema/tests/fixtures/shape-paths.json";
import { sideDashLines } from "../export/svg/shapes";
import { capPath, ellipseArcPath, smoothRectPath } from "./shapePaths";
import { endCaps, fillPaths, networkFromPath, roundedNetwork, strokePath } from "./vector";
import { parseSvgPath, toSvgD } from "./vectorPath";

// The same cases as crates/vangogh-schema/tests/integration/shape_paths.rs (`BLESS=1` there regenerates them).
type Case = Record<string, unknown> & { kind: string; expect: unknown };
const round = (v: number) => {
  const r = Math.round(v * 1e6) / 1e6;
  return r === 0 ? 0 : r;
};

function result(c: Case): unknown {
  const size = { w: c.w as number, h: c.h as number };
  switch (c.kind) {
    case "smoothRect": {
      const els = smoothRectPath(size, c.radius as number, c.smoothing as number);
      return els ? toSvgD(els) : null;
    }
    case "ellipseArc": {
      const els = ellipseArcPath(size, c.arc as ArcData);
      return els ? toSvgD(els) : null;
    }
    case "cap": {
      const r = capPath(c.cap as LineCap, c.weight as number);
      return r ? [toSvgD(r.els), r.filled] : null;
    }
    case "network": {
      const net: VectorNetwork = networkFromPath(parseSvgPath(c.d as string));
      ((c.radii as (number | null)[] | undefined) ?? []).forEach((r, i) => {
        if (r !== null) net.vertices[i]!.cornerRadius = r;
      });
      ((c.caps as (LineCap | null)[] | undefined) ?? []).forEach((cap, i) => {
        if (cap !== null) net.vertices[i]!.cap = cap;
      });
      const r = roundedNetwork(net);
      return {
        stroke: toSvgD(strokePath(r)),
        fills: fillPaths(r).map((f) => toSvgD(f.els)),
        caps: endCaps(r).map((e) => [round(e.pos.x), round(e.pos.y), round(e.dir.x), round(e.dir.y), e.cap]),
      };
    }
    case "sideDashes": {
      const [x, y, w, h] = c.outer as number[];
      return sideDashLines({ x: x!, y: y!, w: w!, h: h!, radii: [[0, 0], [0, 0], [0, 0], [0, 0]] }, c.weights as StrokeWeights).map((l) => [round(l.from.x), round(l.from.y), round(l.to.x), round(l.to.y), round(l.weight)]);
    }
  }
  throw new Error(`unknown case ${c.kind}`);
}

describe("shape paths (shared with Rust)", () => {
  for (const c of fixtures as Case[]) {
    it(`${c.kind} ${JSON.stringify(c).slice(0, 80)}`, () => {
      expect(result(c)).toEqual(c.expect);
    });
  }
});
