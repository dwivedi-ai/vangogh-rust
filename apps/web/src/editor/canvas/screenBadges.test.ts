import { describe, expect, it } from "vitest";
import type { CommentThread } from "../../api";
import { PAGE, scene } from "../doc/test-utils";
import { screenBadges, screenOf } from "./screenBadges";

const doc = scene({
  pay: ["frame", { x: 0, y: 0, w: 100, h: 100, children: { card: ["frame", { children: { name: ["text", {}] } }] } }],
  cart: ["frame", { x: 200, y: 0, w: 100, h: 100, children: { list: ["rectangle", {}] } }],
});

const thread = (id: string, nodeId: string | null, point = { x: 0, y: 0 }, resolved = false) =>
  ({ id, resolved, anchor: { pageId: PAGE, nodeId, offset: null, point }, comments: [], createdAt: "", updatedAt: "" }) as unknown as CommentThread;

describe("screen header badges", () => {
  it("finds the screen around a layer", () => {
    expect(screenOf(doc, "name")).toBe("pay");
    expect(screenOf(doc, "pay")).toBe("pay");
  });

  it("counts open comments and pending changes per screen, only where there are some", () => {
    const threads = [thread("a", "name"), thread("b", null, { x: 250, y: 50 }), thread("c", "list", undefined, true), thread("d", null, { x: 150, y: 50 })];
    const badges = screenBadges(doc, PAGE, ["pay", "cart"], threads, ["card", "name"]);
    expect(badges.get("pay")).toEqual({ comments: 1, pending: 2 });
    expect(badges.get("cart")).toEqual({ comments: 1, pending: 0 });
    expect(screenBadges(doc, PAGE, ["pay", "cart"], [], []).size).toBe(0);
  });
});
