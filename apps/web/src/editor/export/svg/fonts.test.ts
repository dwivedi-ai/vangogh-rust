import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../../../api";
import { scene } from "../../doc/test-utils";
import { inlineFonts, textFaces } from "./fonts";

const text = (characters: string, extra: object = {}) => ({
  characters, fontFamily: "Geist", fontSize: 16, fontWeight: 400, letterSpacing: 0, align: "left" as const, resize: "autoWidth" as const, ...extra,
});

describe("SVG fonts (fix 3)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("lists the faces of the visible text, runs included", () => {
    const doc = scene({
      f: ["frame", { w: 200, h: 100, children: {
        a: ["text", { text: text("Bold", { runs: [{ start: 0, end: 4, style: { fontWeight: 700 } }] }) }],
        b: ["text", { text: text("Brand", { fontFamily: "Brand Sans", italic: true }) }],
        hidden: ["text", { visible: false, text: text("Gone", { fontFamily: "Hidden Serif" }) }],
      } }],
    });
    expect(textFaces(doc, "f")).toEqual([
      { family: "Geist", weight: 700, italic: false },
      { family: "Brand Sans", weight: 400, italic: true },
    ]);
  });

  it("embeds the fonts it may share and names the others", async () => {
    vi.spyOn(api, "shareableFonts").mockResolvedValue({
      files: [{
        file: { family: "Geist", weight: [100, 900], italic: false, stem: "Geist-Variable", ext: "ttf" },
        face: { family: "Geist", weight: 400, italic: false },
      }],
      notices: [{ family: "Brand -- Sans", reason: "its licence doesn't say it may be shared", source: "https://example.com" }],
    });
    vi.stubGlobal("fetch", vi.fn(async () => new Response(new Uint8Array([1, 2, 3]))));
    const faces = [{ family: "Geist", weight: 400, italic: false }];
    const svg = await inlineFonts('<svg xmlns="http://www.w3.org/2000/svg" width="1"><g/></svg>', faces);
    expect(svg).toBe(
      '<svg xmlns="http://www.w3.org/2000/svg" width="1">'
      + "<!-- Font \"Brand - - Sans\" is not included: its licence doesn't say it may be shared. Get it from https://example.com. -->"
      + '<defs><style>@font-face{font-family:"Geist";src:url(data:font/ttf;base64,AQID) format("truetype");font-weight:100 900;font-style:normal}</style></defs>'
      + "<g/></svg>",
    );
    expect(await inlineFonts("<svg><g/></svg>", [])).toBe("<svg><g/></svg>");
  });

  it("says where Chrome drops a file's kerning", async () => {
    vi.spyOn(api, "shareableFonts").mockResolvedValue({
      files: [{
        file: { family: "Open Sans", weight: [400, 400], italic: false, stem: "OpenSans-Regular", ext: "ttf", oversizedKerning: 18694 },
        face: { family: "Open Sans", weight: 400, italic: false },
      }],
      notices: [],
    });
    vi.stubGlobal("fetch", vi.fn(async () => new Response(new Uint8Array([1]))));
    const svg = await inlineFonts("<svg><g/></svg>", [{ family: "Open Sans", weight: 400, italic: false }]);
    expect(svg).toContain(
      "<svg><!-- Chrome sets Open Sans without kerning from this file: its kerning table holds 18694 pairs in one part, "
      + "more than the 10922 a part can hold, and Chrome drops it. The canvas kerns it. --><defs>",
    );
  });

  it("fails rather than export without a font it listed", async () => {
    vi.spyOn(api, "shareableFonts").mockResolvedValue({
      files: [{ file: { family: "Geist", weight: [400, 400], italic: false, stem: "Geist-Regular", ext: "ttf" }, face: { family: "Geist", weight: 400, italic: false } }],
      notices: [],
    });
    vi.stubGlobal("fetch", vi.fn(async () => new Response(null, { status: 404 })));
    await expect(inlineFonts("<svg></svg>", [{ family: "Geist", weight: 400, italic: false }])).rejects.toThrow("no longer installed");
  });
});
