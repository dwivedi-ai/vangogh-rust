import { describe, expect, it } from "vitest";
import { componentTinted, frameLike, inInstance, takesLayers } from "../doc/kinds";
import { marqueeHits, pickTarget } from "../doc/selection";
import { PAGE, scene } from "../doc/test-utils";
import { changedUnits, outerInstance } from "./ComponentSection";
import { unitLabel } from "./componentActions";

/** A screen holding an instance (label + nested icon instance) and a main component. */
function doc() {
  return scene({
    "1:1": [
      "frame",
      {
        w: 400,
        h: 400,
        children: {
          "1:2": [
            "instance",
            {
              w: 100,
              h: 40,
              instance: { componentId: "1:9", overrides: { "1:10": ["fills"], "1:11": ["visible"], "1:11;1:20": ["text.characters"] } },
              children: {
                "1:3": ["text", { w: 50, h: 20, instanceSource: ["1:10"] }],
                "1:4": ["instance", { w: 20, h: 20, instanceSource: ["1:11"], instance: { componentId: "1:19" }, children: { "1:5": ["text", { w: 10, h: 10, instanceSource: ["1:11", "1:20"] }] } }],
              },
            },
          ],
        },
      },
    ],
    "1:9": ["component", { x: 500, w: 100, h: 40, children: { "1:10": ["text", { w: 50, h: 20 }] } }],
  });
}

describe("components and instances in the editor", () => {
  it("groups kinds: frame-like, takes layers, inside an instance", () => {
    const d = doc();
    expect(frameLike(d.get("1:2"))).toBe(true);
    expect(takesLayers(d.get("1:2"))).toBe(false);
    expect(takesLayers(d.get("1:9"))).toBe(true);
    expect(inInstance(d.get("1:3"))).toBe(true);
    expect(inInstance(d.get("1:2"))).toBe(false);
  });

  it("tints mains, instances and their layers", () => {
    const d = doc();
    for (const id of ["1:2", "1:3", "1:5", "1:9", "1:10"]) expect(componentTinted(d, id), id).toBe(true);
    expect(componentTinted(d, "1:1")).toBe(false);
  });

  it("a click on a layer of an instance selects the instance; ⌘-click goes deep", () => {
    const d = doc();
    const path = ["1:1", "1:2", "1:4", "1:5"];
    expect(pickTarget(d, path, [], false)).toBe("1:2");
    expect(pickTarget(d, path, [], true)).toBe("1:5");
    // After diving in, the selected layer stays pickable (it can be dragged… or not, but selected).
    expect(pickTarget(d, path, ["1:4"], false)).toBe("1:4");
    // A top-level instance is one layer too.
    const top = scene({ "2:1": ["instance", { w: 50, h: 50, instance: { componentId: "x" }, children: { "2:2": ["rectangle", { instanceSource: ["y"] }] } }] });
    expect(pickTarget(top, ["2:1", "2:2"], [], false)).toBe("2:1");
  });

  it("a marquee doesn't reach into an instance", () => {
    const d = doc();
    expect(marqueeHits(d, PAGE, { x: -10, y: -10, w: 120, h: 60 })).toEqual(["1:2"]);
  });

  it("lists an instance's changes, a layer's own, a nested instance's with its layers'", () => {
    const d = doc();
    expect(outerInstance(d, "1:5")).toBe("1:2");
    expect(changedUnits(d, "1:2")).toEqual(["fills", "text.characters", "visible"]);
    expect(changedUnits(d, "1:3")).toEqual(["fills"]);
    expect(changedUnits(d, "1:4")).toEqual(["text.characters", "visible"]);
    expect(changedUnits(d, "1:10")).toEqual([]);
    expect(unitLabel("text.characters")).toBe("text");
    expect(unitLabel("autoLayout.paddingLeft")).toBe("padding left");
  });
});
