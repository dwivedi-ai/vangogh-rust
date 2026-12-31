import type { VectorNetwork } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import netCases from "../../../../../crates/vangogh-schema/tests/fixtures/vector-network.json";
import { distanceToNetwork, fillPaths, fittedNetwork, insideNetworkFill, networkBounds, networkFromPath, strokeD } from "./vector";
import { parseSvgPath, toSvgD } from "./vectorPath";

const net = (d: string, rule: "nonzero" | "evenodd" = "nonzero") => networkFromPath(parseSvgPath(d), rule);
const z = { x: 0, y: 0 };

type NetCase = { name: string; d: string; rule: "nonzero" | "evenodd"; expect: { network: VectorNetwork; stroke: string; fills: { rule: string; d: string }[] } };

// The same cases as crates/vangogh-schema/tests/integration/vector_network.rs (H1.MIRR): path → network, its
// stroke and its fills.
describe("vector networks from path data (shared with Rust)", () => {
  for (const c of netCases as NetCase[]) {
    it(c.name, () => {
      const n = net(c.d, c.rule);
      expect(n).toEqual(c.expect.network);
      expect(strokeD(n)).toBe(c.expect.stroke);
      expect(fillPaths(n).map((f) => ({ rule: f.rule, d: toSvgD(f.els) }))).toEqual(c.expect.fills);
    });
  }
});

describe("vector networks", () => {
  it("strokes branches as separate chains", () => {
    const t: VectorNetwork = {
      vertices: [{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 20, y: 0 }, { x: 10, y: 10 }],
      segments: [
        { start: 0, end: 1, tangentStart: z, tangentEnd: z },
        { start: 1, end: 2, tangentStart: z, tangentEnd: z },
        { start: 1, end: 3, tangentStart: z, tangentEnd: z },
      ],
      regions: [],
    };
    expect(strokeD(t)).toBe("M0 0 L10 0 M10 0 L20 0 M10 0 L10 10");
  });

  it("keeps holes with their winding rule", () => {
    const n = net("M0 0 H30 V30 H0 Z M10 10 H20 V20 H10 Z", "evenodd");
    const f = fillPaths(n);
    expect(f[0]!.rule).toBe("evenodd");
    expect(toSvgD(f[0]!.els)).toBe("M0 0 L30 0 L30 30 L0 30 Z M10 10 L20 10 L20 20 L10 20 Z");
    expect(insideNetworkFill(n, { x: 5, y: 5 })).toBe(true);
    expect(insideNetworkFill(n, { x: 15, y: 15 })).toBe(false);
    // The same loops with nonzero (same direction) fill the hole.
    expect(insideNetworkFill(net("M0 0 H30 V30 H0 Z M10 10 H20 V20 H10 Z"), { x: 15, y: 15 })).toBe(true);
  });

  it("measures tight bounds and stretches onto a box", () => {
    const n = net("M0 0 C0 -10 20 -10 20 0");
    expect(networkBounds(n)!.y).toBeCloseTo(-7.5);
    const f = fittedNetwork(net("M10 20 L30 20 L30 60"), { w: 40, h: 20 });
    expect(f.vertices[0]).toEqual({ x: 0, y: 0 });
    expect(f.vertices[2]).toEqual({ x: 40, y: 20 });
    expect(fittedNetwork(net("M0 0 L10 0"), { w: 20, h: 0 }).vertices[1]).toEqual({ x: 20, y: 0 });
  });

  it("hit tests strokes by distance", () => {
    const n = net("M0 0 L100 100");
    expect(distanceToNetwork(n, { x: 50, y: 52 })).toBeCloseTo(Math.SQRT2, 3);
    expect(distanceToNetwork(n, { x: 120, y: 100 })).toBeCloseTo(20);
  });
});

describe("vector placement", () => {
  it("previews setNetwork exactly as the server commits it", async () => {
    const { networkOverride, transformNetwork } = await import("./vector");
    const o = networkOverride({ transform: { a: 1, b: 0, c: 0, d: 1, e: 50, f: 50 } }, net("M-10 -10 L20 20 L20 0 Z"));
    expect(o.transform).toMatchObject({ e: 40, f: 40 });
    expect(o.size).toEqual({ w: 30, h: 30 });
    expect(o.vector!.vertices[0]).toEqual({ x: 0, y: 0 });
    const rotated = transformNetwork(net("M0 0 C10 0 10 0 10 10"), { a: 0, b: 1, c: -1, d: 0, e: 0, f: 0 });
    expect(rotated.vertices[1]).toEqual({ x: -10, y: 10 });
    expect(rotated.segments[0]!.tangentStart).toEqual({ x: 0, y: 10 });
  });
});
