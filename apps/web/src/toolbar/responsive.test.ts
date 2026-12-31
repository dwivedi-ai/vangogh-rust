import { describe, expect, it } from "vitest";
import { compactDock, dockTier, drawerOverlays } from "./responsive";
import { getToolbarSet, parseToolbarSet } from "./toolbar";

describe("responsive tool dock (Atelier E-01b)", () => {
  it("keeps the full dock until the window is phone-wide or a drawer covers the canvas", () => {
    expect(dockTier({ narrow: false, small: false, drawer: null })).toBe("full");
    // Desktop: the right drawer state is the docked inspector, not an overlay.
    expect(dockTier({ narrow: false, small: false, drawer: "right" })).toBe("full");
    expect(dockTier({ narrow: true, small: false, drawer: "right" })).toBe("full");
    expect(dockTier({ narrow: true, small: false, drawer: "left" })).toBe("minimal");
    expect(dockTier({ narrow: true, small: true, drawer: null })).toBe("touch");
    expect(dockTier({ narrow: true, small: true, drawer: "right" })).toBe("minimal");
    expect(drawerOverlays("left", false, false)).toBe(false);
  });

  it("phone: Move, Hand, Frame, Text, Comment, More tools and Ask AI", () => {
    const dock = compactDock(getToolbarSet("quick-edit"), "touch");
    expect(dock.tools).toEqual(["move", "hand", "frame", "text", "comment"]);
    expect(dock.ai).toBe("ask-ai");
    expect(dock.featured).toEqual(["rect", "ellipse", "pen", "pencil", "image"]);
    // Nothing in the set is lost: every other tool is under More tools.
    const shown = [...dock.tools, ...dock.featured, ...dock.rest, dock.ai];
    expect(new Set(shown).size).toBe(shown.length);
    expect(dock.rest).toContain("toolbar-settings");
    expect(dock.rest).not.toContain("rect");
  });

  it("with a drawer open: Move, Comment, More tools and Ask AI", () => {
    const dock = compactDock(getToolbarSet("quick-edit"), "minimal");
    expect(dock.tools).toEqual(["move", "comment"]);
    expect(dock.ai).toBe("ask-ai");
    expect(dock.featured.slice(0, 3)).toEqual(["hand", "frame", "text"]);
  });

  it("fills a custom set's dock from its own tools, in its order", () => {
    const r = parseToolbarSet({ id: "mine", name: "Mine", groups: [{ kind: "single", items: ["select-elements"] }, { kind: "single", items: ["comment"] }, { kind: "single", items: ["measure"] }] });
    if (!r.ok) throw new Error(r.errors.join());
    const dock = compactDock(r.set, "minimal");
    expect(dock.tools).toEqual(["comment", "select-elements"]);
    expect(dock.ai).toBeNull();
    expect(dock.rest).toEqual(["measure"]);
  });
});
