import { describe, expect, it } from "vitest";
import { instanceSlots } from "./kinds";
import { scene } from "./test-utils";

describe("instance slots", () => {
  it("are the instance's copies of slot frames, not a nested instance's", () => {
    const d = scene({
      "1:1": [
        "instance",
        {
          instance: { componentId: "9:9" },
          children: {
            "1:2": ["frame", { instanceSource: ["9:2"], componentPropertyReferences: { slot: "Body#1:1" }, children: { "1:3": ["rectangle", {}] } }],
            "1:4": ["frame", { instanceSource: ["9:4"], children: { "1:5": ["frame", { instanceSource: ["9:5"], componentPropertyReferences: { slot: "Footer#1:2" } }] } }],
            "1:6": ["instance", { instanceSource: ["9:6"], instance: { componentId: "8:8" }, children: { "1:7": ["frame", { instanceSource: ["9:6", "8:2"], componentPropertyReferences: { slot: "X#1:3" } }] } }],
          },
        },
      ],
      "2:1": ["frame", { componentPropertyReferences: { slot: "Main#1:4" } }],
    });
    expect(instanceSlots(d, "1:1")).toEqual(["1:2", "1:5"]);
    expect(instanceSlots(d, "1:6")).toEqual(["1:7"]);
    expect(instanceSlots(d, "2:1")).toEqual([]);
  });
});
