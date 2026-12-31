import { describe, expect, it } from "vitest";
import { fitsLabel, headerInView, LABEL_MIN_WIDTH, labelRooms, showsFrameLabel } from "./ScreenHeader";

describe("frame name labels (UF2.38a, the user's Figma check)", () => {
  it("hide below 10 screen px of frame width", () => {
    expect(LABEL_MIN_WIDTH).toBe(10);
    // 100 × 100: hidden at 9%, shown at 10% and 50%.
    expect(showsFrameLabel(100 * 0.09)).toBe(false);
    expect(showsFrameLabel(100 * 0.1)).toBe(true);
    expect(showsFrameLabel(100 * 0.5)).toBe(true);
    // 16 × 16 at 62%: 9.92 px, hidden.
    expect(showsFrameLabel(16 * 0.62)).toBe(false);
  });

  it("culls labels outside the camera but includes a partially visible label above a frame", () => {
    const frame = { x: 100, y: 50, w: 80, h: 70 };
    const canvas = { width: 320, height: 160 };
    const visible = (panX: number, panY: number, zoom: number) => headerInView(frame, { panX, panY, zoom }, canvas);
    expect(visible(-350, 80, 2)).toBe(true); // last 10 px, label above the bottom edge
    expect(visible(-350, 80, 1)).toBe(false); // off the left edge
    expect(visible(380, 0, 1)).toBe(false);
    expect(visible(0, -240, 1)).toBe(false);
    expect(visible(0, 240, 1)).toBe(false);
    expect(visible(0, 0, 0.1)).toBe(false); // below minimum width
  });
});

describe("screen header parts (Atelier E-01b)", () => {
  it("drops comment metadata below 160 px and the device group below 120 px", async () => {
    const { headerParts } = await import("./ScreenHeader");
    expect(headerParts(200)).toEqual({ device: true, comments: true });
    expect(headerParts(159)).toEqual({ device: true, comments: false });
    expect(headerParts(119)).toEqual({ device: false, comments: false });
    // An open device menu keeps its group while the camera moves.
    expect(headerParts(80, true)).toEqual({ device: true, comments: false });
  });
});

describe("label room (creator, 2026-12-15: zoomed out, labels piled onto the frames above)", () => {
  it("measures the gap to the nearest frame above that shares columns", () => {
    const rooms = labelRooms(new Map([
      ["a", { x: 0, y: 0, w: 1440, h: 900 }],
      ["b", { x: 0, y: 1220, w: 1440, h: 900 }], // 320 below a
      ["c", { x: 2000, y: 1220, w: 390, h: 800 }], // nothing above it
      ["d", { x: 100, y: 500, w: 100, h: 100 }], // inside a: no room
    ]));
    expect(rooms.get("a")).toBe(Number.POSITIVE_INFINITY);
    expect(rooms.get("b")).toBe(320);
    expect(rooms.get("c")).toBe(Number.POSITIVE_INFINITY);
    expect(rooms.get("d")).toBe(0);
  });

  it("shows a label only where it fits above its frame", () => {
    // 320 px gap: a screen header (28 px) fits from about 9 % zoom, not at 3 %.
    expect(fitsLabel(320, 0.03, false)).toBe(false);
    expect(fitsLabel(320, 0.09, false)).toBe(true);
    expect(fitsLabel(320, 0.08, true)).toBe(true); // a plain frame's name needs 24
    expect(fitsLabel(Number.POSITIVE_INFINITY, 0.01, false)).toBe(true);
  });
});
