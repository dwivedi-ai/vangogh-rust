import type { Node } from "@vangogh/engine";
import type { NumberValue } from "@vangogh/ui";

/** One value for all nodes, or "mixed". */
export function common<T>(nodes: readonly Node[], get: (n: Node) => T): T | "mixed" {
  const first = get(nodes[0]!);
  return nodes.every((n) => Object.is(get(n), first)) ? first : "mixed";
}

export const asNumber = (v: number | "mixed", digits = 2): NumberValue => (v === "mixed" ? "mixed" : Math.round(v * 10 ** digits) / 10 ** digits);
