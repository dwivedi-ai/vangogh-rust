import { previewDraft, type Op } from "@vangogh/engine";
import { afterEach, describe, expect, it } from "vitest";
import { useStatusLine } from "../messages";
import { heldBySuggestion } from "./actions";
import { describeSuggestion, inSuggestion, placementDoc, shownDoc, useScene } from "./scene";
import { containerAt } from "./selection";
import { PAGE, scene } from "./test-utils";

const edited = scene({
  card: ["frame", { x: 100, y: 50, w: 200, h: 100, children: { title: ["text", { x: 10, y: 10 }] } }],
  panel: ["frame", { x: 400, y: 50, w: 200, h: 200 }],
  note: ["rectangle", { x: 0, y: 300 }],
  gone: ["rectangle", { x: 0, y: 400 }],
  still: ["rectangle", { x: 0, y: 500 }],
});

const set = (id: string, path: string, value: unknown): Op => ({ op: "set", id, path, value });
// The draft moves the card down 200, recolours the panel in place, adds a badge inside the panel
// and removes "gone".
const preview = previewDraft(edited, [
  set("card", "transform", { a: 1, b: 0, c: 0, d: 1, e: 100, f: 250 }),
  set("panel", "opacity", 0.5),
  { op: "create", node: { ...edited.get("note")!, id: "badge", parent: "panel", index: "b" } },
  { op: "delete", id: "gone" },
]);

function show() {
  useScene.setState({ doc: preview.doc, suggestion: describeSuggestion("R", preview, edited) });
}

afterEach(() => {
  useScene.setState({ doc: null, suggestion: null });
  useStatusLine.setState({ message: null });
});

describe("the shown suggestion", () => {
  it("holds what it adds or changes, and what it draws elsewhere", () => {
    const s = describeSuggestion("R", preview, edited);
    expect([...s.held].sort()).toEqual(["badge", "card", "panel", "title"]);
    // The panel changes where it is: it stays a place for new layers.
    expect([...s.moved].sort()).toEqual(["badge", "card", "title"]);
  });

  it("holds only what it draws: a layer it removes is left to Review's conflicts", () => {
    show();
    expect(inSuggestion("gone")).toBe(false);
    expect(inSuggestion("still")).toBe(false);
    expect(inSuggestion("title")).toBe(true);
    expect(shownDoc()).toBe(preview.doc);
  });

  it("places new layers only in layers the edited document has where they are drawn", () => {
    show();
    const place = placementDoc()!;
    expect(place.get("card")).toBeUndefined();
    expect(place.get("badge")).toBeUndefined();
    expect(place.get("panel")).toBeDefined();
    expect(place.children(PAGE)).not.toContain("card");
    expect(place.children("panel")).toEqual([]);
    // The card is drawn at 100,250: a layer made there goes on the page, not into the card at 100,50.
    expect(containerAt(place, PAGE, { x: 150, y: 300 })).toBe(PAGE);
    // The recoloured panel still takes it.
    expect(containerAt(place, PAGE, { x: 450, y: 100 })).toBe("panel");
    // Same suggestion, same view (the hit index caches per document).
    expect(placementDoc()).toBe(place);
  });

  it("refuses to edit held layers, saying so on the status line", () => {
    show();
    expect(heldBySuggestion(["still"])).toBe(false);
    expect(useStatusLine.getState().message).toBeNull();
    expect(heldBySuggestion(["still", "card"])).toBe(true);
    // The run isn't waiting for review here: no Review action yet.
    expect(useStatusLine.getState().message).toMatchObject({ text: "This is part of the AI suggestion. You can accept it when the run finishes." });
    expect(useStatusLine.getState().message?.action).toBeUndefined();
  });

  it("holds nothing while no suggestion is shown", () => {
    useScene.setState({ doc: preview.doc, suggestion: null });
    expect(heldBySuggestion(["card"])).toBe(false);
    expect(inSuggestion("card")).toBe(false);
  });
});
