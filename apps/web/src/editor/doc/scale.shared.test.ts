import type { Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-commands/tests/fixtures/scale.json";
import { scaledProps } from "./scale";

type Case = { name: string; k: number; node: Node; expect: Node };

// The same cases as `node.scale`'s `scaled_props` (crates/vangogh-commands/src/tests/shared.rs; H1 D12).
describe("scaled properties (shared with Rust)", () => {
  for (const c of fixtures as unknown as Case[]) {
    it(c.name, () => {
      expect({ ...c.node, ...scaledProps(c.node, c.k) }).toEqual(c.expect);
    });
  }
});
