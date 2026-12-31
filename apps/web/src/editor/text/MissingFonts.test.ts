import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render } from "@testing-library/react";
import { DocMirror, type Document } from "@vangogh/engine";
import { createElement } from "react";
import { describe, expect, it, vi } from "vitest";
import { fontKey } from "../../api/fonts";
import { keys } from "../../api/queries";
import { scene } from "../doc/test-utils";
import { useVersionPreview } from "../doc/versionPreview";
import { MissingFontsButton, missingFamilies, usedFamilies } from "./MissingFonts";

describe("missing fonts", () => {
  it("skips geometry-only rescans and detects different previews with the same text revision", () => {
    const client = new QueryClient();
    client.setQueryData(keys.fonts, { revision: "a", families: [{ family: "Installed" }] });
    const app = () => createElement(QueryClientProvider, { client }, createElement(MissingFontsButton));
    const show = (doc: DocMirror) => act(() => useVersionPreview.setState({ preview: {
      doc, version: { id: "v1" } as never, returnPage: null,
    } }));
    const first = scene({ "1:1": ["text", { text: {
      characters: "Text", fontFamily: "Lost", fontSize: 16, fontWeight: 400, letterSpacing: 0, align: "left", resize: "autoWidth",
    } }] });
    const walk = vi.spyOn(first, "subtree");
    const view = render(app());
    try {
      show(first);
      expect(view.queryByRole("button", { name: "1 missing font" })).toBeTruthy();
      first.applyLenient([{ op: "set", id: "1:1", path: "transform.e", value: 10 }]);
      view.rerender(app());
      expect(walk).toHaveBeenCalledTimes(1);
      const other = scene({});
      expect(first.textRevision).toBe(other.textRevision);
      show(other);
      expect(view.queryByRole("button", { name: "1 missing font" })).toBeNull();
      show(first);
      expect(view.queryByRole("button", { name: "1 missing font" })).toBeTruthy();
    } finally {
      view.unmount();
      client.clear();
      useVersionPreview.setState({ preview: null });
    }
  });

  it("lists used families that aren't installed, once the font list is known", () => {
    const used = new Map([["Geist", 3], ["Imaginary Sans", 2], ["Arial", 1], ["Another", 1]]);
    expect(missingFamilies(used, undefined)).toEqual([]);
    expect(missingFamilies(new Map([["Open Sans", 2]]), new Set([fontKey("OPEN SANS")]))).toEqual([]);
    expect(missingFamilies(used, new Set(["Geist", "Arial"].map(fontKey)))).toEqual([
      { family: "Another", layers: 1 },
      { family: "Imaginary Sans", layers: 2 },
    ]);
  });

  it("collects families from base styles and styled ranges across the document", () => {
    const text = (fontFamily: string, runs?: unknown) => ({ characters: "abc", fontFamily, fontWeight: 400, fontSize: 16, letterSpacing: 0, align: "left", resize: "autoWidth", runs });
    const node = (id: string, parent: string, t: unknown) => ({ id, kind: "text", parent, index: "V", name: id, text: t });
    const doc = new DocMirror({
      format: "vangogh/0",
      nodes: {
        "0:0": { id: "0:0", kind: "document", parent: null, index: "V", name: "D" },
        "0:1": { id: "0:1", kind: "page", parent: "0:0", index: "V", name: "P", page: { background: { r: 1, g: 1, b: 1, a: 1 } } },
        "0:2": { id: "0:2", kind: "page", parent: "0:0", index: "W", name: "P2", page: { background: { r: 1, g: 1, b: 1, a: 1 } } },
        "1:1": node("1:1", "0:1", text("Inter", [{ start: 0, end: 1, style: { fontFamily: "Lost" } }])),
        "1:2": node("1:2", "0:2", text("Inter")),
      },
    } as unknown as Document);
    expect([...usedFamilies(doc)]).toEqual([["Inter", 2], ["Lost", 1]]);
  });
});
