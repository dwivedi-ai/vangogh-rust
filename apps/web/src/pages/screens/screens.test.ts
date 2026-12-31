import { describe, expect, it } from "vitest";
import type { CommentThread } from "../../api";
import { scene } from "../../editor/doc/test-utils";
import { collectScreens, filterScreens, groupScreens, NO_SECTION } from "./screens";

let nextThread = 0;
const thread = (over: Partial<CommentThread["anchor"]>, resolved = false): CommentThread => ({
  id: String(++nextThread),
  anchor: { pageId: "0:1", point: { x: 0, y: 0 }, ...over },
  resolved,
  createdAt: "",
  updatedAt: "",
  comments: [],
});

describe("screens overview", () => {
  const doc = scene({
    login: ["frame", { x: 0, y: 0, w: 393, h: 852, name: "Login", screen: { device: "phone" }, children: { btn: ["rectangle", { x: 10, y: 10 }] } }],
    home: ["frame", { x: 500, y: 0, w: 1440, h: 1024, name: "Home", screen: { device: "desktop" } }],
    hidden: ["frame", { x: 0, y: 2000, w: 100, h: 100, visible: false }],
    note: ["rectangle", { x: -300, y: 0 }],
  });

  it("lists visible screens with device, size and open comments", () => {
    const cards = collectScreens(doc, [
      thread({ nodeId: "btn", offset: { x: 1, y: 1 } }), // on a layer inside Login
      thread({ point: { x: 600, y: 100 } }), // a page pin over Home
      thread({ nodeId: "login", offset: { x: 0, y: 0 } }, true), // resolved
      thread({ point: { x: -1000, y: 0 } }), // on empty canvas
    ]);
    expect(cards.map((c) => [c.name, c.device, c.w, c.h, c.openComments])).toEqual([
      ["Login", "phone", 393, 852, 1],
      ["Home", "desktop", 1440, 1024, 1],
    ]);
    expect(cards[1]!.bounds).toEqual({ x: 500, y: 0, w: 1440, h: 1024 });
  });

  it("groups by page or by device (desktop first)", () => {
    const cards = collectScreens(doc);
    expect(groupScreens(cards, "page").map((g) => [g.label, g.cards.length])).toEqual([["0:1", 2]]);
    expect(groupScreens(cards, "device").map((g) => g.label)).toEqual(["Desktop", "Phone"]);
  });

  it("counts frames in sections as screens and groups by the innermost section (P1.7.4b)", () => {
    const d = scene({
      onboarding: ["section", { x: 0, y: 0, w: 1000, h: 1000, name: "Onboarding", children: {
        welcome: ["frame", { x: 20, y: 60, w: 393, h: 852, name: "Welcome" }],
        flows: ["section", { x: 450, y: 40, w: 500, h: 900, name: "Sign-up flow", children: { email: ["frame", { x: 20, y: 40, w: 393, h: 852, name: "Email" }] } }],
      } }],
      settings: ["frame", { x: 1200, y: 0, w: 393, h: 852, name: "Settings" }],
    });
    const cards = collectScreens(d);
    expect(cards.map((c) => [c.name, c.sectionName])).toEqual([
      ["Welcome", "Onboarding"],
      ["Email", "Sign-up flow"],
      ["Settings", null],
    ]);
    expect(cards[1]!.bounds).toMatchObject({ x: 470, y: 80 });
    expect(groupScreens(cards, "section").map((g) => [g.label, g.cards.map((c) => c.name)])).toEqual([
      ["Onboarding", ["Welcome"]],
      ["Sign-up flow", ["Email"]],
      [NO_SECTION, ["Settings"]],
    ]);
  });
});

describe("screen search", () => {
  const card = (name: string, pageName = "Page 1", sectionName: string | null = null) =>
    ({ id: name, pageId: "p", pageName, name, device: "phone", bounds: { x: 0, y: 0, w: 1, h: 1 }, w: 1, h: 1, openComments: 0, sectionId: sectionName, sectionName }) as const;
  const cards = [card("Payment"), card("Order summary", "Checkout"), card("Receipt", "Page 1", "Post-purchase")];

  it("matches every word in the name, page or section, ignoring case", () => {
    expect(filterScreens(cards, "pay").map((c) => c.name)).toEqual(["Payment"]);
    expect(filterScreens(cards, "checkout ORDER").map((c) => c.name)).toEqual(["Order summary"]);
    expect(filterScreens(cards, "purchase").map((c) => c.name)).toEqual(["Receipt"]);
    expect(filterScreens(cards, "order receipt")).toEqual([]);
  });

  it("keeps every screen for an empty query", () => {
    expect(filterScreens(cards, "  ")).toHaveLength(3);
  });
});
