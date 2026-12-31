import { paintColor } from "../paint/color";
import { describe, expect, it } from "vitest";
import { looksLikeSvg } from "./transfer";
import { attachImages, describeSkipped, parseColor, parseTransform, svgToNodes, SvgImportError, type LoadedImage } from "./svgImport";

describe("parseColor", () => {
  it("reads hex, rgb() and names; none is null", () => {
    expect(parseColor("#F00")).toEqual({ r: 1, g: 0, b: 0, a: 1 });
    expect(parseColor("#1473e680")?.a).toBeCloseTo(128 / 255);
    expect(parseColor("rgb(20, 115, 230)")).toEqual({ r: 20 / 255, g: 115 / 255, b: 230 / 255, a: 1 });
    expect(parseColor("rgba(0 0 0 / 50%)")).toEqual({ r: 0, g: 0, b: 0, a: 0.5 });
    expect(parseColor("navy")).toEqual({ r: 0, g: 0, b: 128 / 255, a: 1 });
    expect(parseColor("none")).toBeNull();
    expect(parseColor("url(#grad)")).toBeNull();
    expect(parseColor("hsl(1 2 3)")).toBeNull();
  });
});

describe("parseTransform", () => {
  it("composes left to right", () => {
    expect(parseTransform("translate(10 20) scale(2)")).toEqual({ a: 2, b: 0, c: 0, d: 2, e: 10, f: 20 });
    const r = parseTransform("rotate(90 10 10)");
    expect(r.a).toBeCloseTo(0);
    expect(r.e).toBeCloseTo(20);
    expect(r.f).toBeCloseTo(0);
    expect(parseTransform(null)).toEqual({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 });
  });
});

describe("svgToNodes paths (P3.1)", () => {
  it("imports paths, polygons and polylines as vectors with transforms baked in", () => {
    const r = svgToNodes(`<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
      <path d="M20 6 9 17l-5-5"/>
      <circle cx="12" cy="12" r="10"/>
      <path transform="translate(2 2)" fill="#f00" stroke="none" fill-rule="evenodd" d="M0 0h10v10H0z M3 3h4v4H3z"/>
      <polyline points="1 1 5 5 9 1"/>
      <path d="M2 2 A 4 4 0 0 1 10 2"/>
      <path d="M0 0 Q"/>
    </svg>`);
    const vectors = r.nodes.filter((n) => n.kind === "vector");
    expect(vectors.map((n) => n.name)).toEqual(["Vector 1", "Vector 2", "Polyline 1", "Vector 3"]);
    const check = vectors[0]!;
    // Lucide's check mark: (20,6) → (9,17) → (4,12); the layer sits at its bounds.
    expect(check.transform).toMatchObject({ e: 4, f: 6 });
    expect(check.size).toEqual({ w: 16, h: 11 });
    expect(check.vector!.vertices[0]).toEqual({ x: 16, y: 0 });
    expect(check.strokeWeight).toBe(2);
    expect(check.strokeStyle).toEqual({ dashes: [], cap: "round", join: "round" });
    expect(check.fills).toEqual([]);
    const holed = vectors[1]!;
    expect(holed.transform).toMatchObject({ e: 2, f: 2 });
    expect(holed.vector!.regions[0]!.windingRule).toBe("evenodd");
    expect(holed.vector!.regions[0]!.loops).toHaveLength(2);
    expect(holed.strokes).toEqual([]);
    expect(vectors[3]!.size.h).toBeCloseTo(4, 3);
    expect(r.skipped).toEqual({ path: 1 });
  });
});

describe("svgToNodes", () => {
  it("uses the file default only when the SVG has no explicit or inherited family", () => {
    const imported = svgToNodes(`<svg xmlns="http://www.w3.org/2000/svg" width="200" height="90">
      <text>Book</text><g font-family="Caption"><text>Note</text>
        <text style="font-family: 'Display', sans-serif">Title</text></g>
    </svg>`, "Example", "Reader's Serif");
    expect(imported.nodes.flatMap(n => n.text ? [n.text.fontFamily] : [])).toEqual(["Reader's Serif", "Caption", "Display"]);
  });

  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 100 50">
    <rect id="bg" width="100" height="50" rx="4" fill="#fff"/>
    <g fill="#1473E6" opacity="0.5" transform="translate(10 5)">
      <circle cx="10" cy="10" r="10"/>
      <ellipse cx="40" cy="10" rx="8" ry="4" stroke="black" stroke-width="2" fill="none"/>
    </g>
    <line x1="0" y1="40" x2="30" y2="40" stroke="red"/>
    <line x1="0" y1="45" x2="30" y2="45"/>
    <text x="50" y="30" font-size="12" font-weight="bold" style="fill: rgb(0,0,0)">Hello  world</text>
    <path d="M0 0L10 10"/><path d="M1 1"/><polygon points="0,0 1,1 1,0"/>
    <defs><linearGradient id="g"/></defs>
  </svg>`;

  it("makes a frame of its viewBox size with layers for basic shapes", () => {
    const r = svgToNodes(svg, "Logo");
    expect([r.w, r.h]).toEqual([200, 100]);
    const [frame, ...layers] = r.nodes;
    expect(frame).toMatchObject({ kind: "frame", name: "Logo", parent: null, size: { w: 200, h: 100 }, clipsContent: true });
    expect(layers.map((n) => [n.kind, n.name])).toEqual([
      ["rectangle", "bg"],
      ["group", "Group 1"],
      ["ellipse", "Ellipse 1"],
      ["ellipse", "Ellipse 2"],
      ["line", "Line 1"],
      ["text", "Hello world"],
      ["vector", "Polygon 1"],
    ]);
    // <g> stays a group (P1.8.2b): its shapes are in it, the rest in the frame.
    const group = layers[1]!;
    expect(layers.map((n) => (n.parent === frame!.id ? "frame" : n.parent === group.id ? "group" : n.parent))).toEqual(["frame", "frame", "group", "group", "frame", "frame", "frame"]);
    expect(new Set(r.nodes.map((n) => n.id)).size).toBe(r.nodes.length);
    // The unstroked straight path and the lone move-to draw nothing, like in a browser.
    expect(r.skipped).toEqual({});
  });

  it("maps the viewBox scale, group transforms, paints and opacity", () => {
    const [, bg, group, circle, ring, line, text] = svgToNodes(svg).nodes;
    // viewBox 100×50 drawn at 200×100: everything is scaled 2x.
    expect(bg!.transform).toEqual({ a: 2, b: 0, c: 0, d: 2, e: 0, f: 0 });
    expect(bg!.cornerRadius).toBe(4);
    expect(paintColor(bg!.fills[0]!)).toEqual({ r: 1, g: 1, b: 1, a: 1 });
    // Circle at cx 10 inside translate(10 5): box origin (10, 5) → ×2 = (20, 10).
    expect(circle!.transform.e).toBe(20);
    expect(circle!.transform.f).toBe(10);
    expect(circle!.size).toEqual({ w: 20, h: 20 });
    // The group carries its opacity (not multiplied into its layers); its box is the server's to fit.
    expect(group!.opacity).toBe(0.5);
    expect(circle!.opacity).toBe(1);
    expect(paintColor(circle!.fills[0]!).b).toBeCloseTo(230 / 255);
    expect(ring!.fills).toEqual([]);
    expect(ring!.strokeWeight).toBe(2);
    expect(line!.size.w).toBe(30);
    expect(line!.strokes).toHaveLength(1);
    expect(text!.text).toMatchObject({ characters: "Hello world", fontSize: 12, fontWeight: 700 });
  });

  it("refuses markup that isn't SVG", () => {
    expect(() => svgToNodes("<html><body/></html>")).toThrow(SvgImportError);
    expect(() => svgToNodes("not xml at all")).toThrow(SvgImportError);
  });

  it("recognizes SVG text and describes what was skipped", () => {
    expect(looksLikeSvg('<?xml version="1.0"?>\n<!-- logo -->\n<svg viewBox="0 0 1 1"/>')).toBe(true);
    expect(looksLikeSvg("  <svg>")).toBe(true);
    expect(looksLikeSvg("hello <svg>")).toBe(false);
    expect(describeSkipped({ path: 2, polygon: 1, image: 1 })).toBe("2 paths, 1 polygon and 1 image");
    expect(describeSkipped({})).toBeNull();
  });
});

describe("svgToNodes groups and images (P1.8.2b)", () => {
  const PNG = "data:image/png;base64,iVBORw0KGgo=";
  const markup = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100" height="100">
    <g id="Card" opacity="0.8">
      <g id="Avatar"><image x="10" y="10" width="20" height="20" href="${PNG}"/></g>
      <image id="Hero" xlink:href="${PNG}" x="0" y="40" width="100" height="30" preserveAspectRatio="xMidYMid slice"/>
      <image id="Stretched" href="https://example.com/pic.png" width="10" height="10" preserveAspectRatio="none"/>
      <image id="Natural" href="${PNG}" x="5" y="5"/>
      <g><defs/></g>
    </g>
    <image href="broken.png" width="5" height="5"/>
  </svg>`;
  const pic: LoadedImage = { hash: "h1", width: 64, height: 48 };

  it("keeps nested groups, drops empty ones and lists the images to load", () => {
    const r = svgToNodes(markup);
    expect(r.nodes.slice(1).map((n) => [n.kind, n.name])).toEqual([
      ["group", "Card"],
      ["group", "Avatar"],
      ["rectangle", "Image 1"],
      ["rectangle", "Hero"],
      ["rectangle", "Stretched"],
      ["rectangle", "Natural"],
      ["rectangle", "Image 2"],
    ]);
    const byName = (name: string) => r.nodes.find((n) => n.name === name)!;
    expect(byName("Avatar").parent).toBe(byName("Card").id);
    expect(byName("Image 1").parent).toBe(byName("Avatar").id);
    expect(byName("Image 1")).toMatchObject({ transform: { e: 10, f: 10 }, size: { w: 20, h: 20 }, opacity: 1 });
    expect(byName("Card").opacity).toBeCloseTo(0.8);
    expect(r.images.map((i) => [r.nodes.find((n) => n.id === i.id)!.name, i.scaleMode, i.natural])).toEqual([
      ["Image 1", "fit", false],
      ["Hero", "fill", false],
      ["Stretched", "crop", false],
      ["Natural", "fit", true],
      ["Image 2", "fit", false],
    ]);
  });

  it("attaches image fills, loading each picture once; failed ones are left out and counted", async () => {
    // A relative href is never loaded: pasted markup has no base, so it would name vanGogh's own server.
    const r = svgToNodes(markup);
    const loaded: string[] = [];
    await attachImages(r, async (href) => {
      loaded.push(href);
      if (href === "https://example.com/pic.png") throw new Error("blocked");
      return pic;
    });
    expect(loaded).toEqual([PNG, "https://example.com/pic.png"]);
    const names = r.nodes.map((n) => n.name);
    expect(names).not.toContain("Stretched");
    expect(names).not.toContain("Image 2");
    expect(r.skipped).toEqual({ image: 2 });
    const hero = r.nodes.find((n) => n.name === "Hero")!;
    expect(hero.fills).toEqual([{ type: "image", hash: "h1", width: 64, height: 48, scaleMode: "fill", scale: 1, opacity: 1, visible: true }]);
    // No width/height in the markup: the picture's natural size.
    expect(r.nodes.find((n) => n.name === "Natural")!.size).toEqual({ w: 64, h: 48 });
  });

  it("drops a group whose only pictures failed", async () => {
    const r = svgToNodes(`<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><g id="G"><g id="H"><image href="x.png" width="5" height="5"/></g></g><rect width="1" height="1"/></svg>`);
    await attachImages(r, async () => null);
    expect(r.nodes.map((n) => n.kind)).toEqual(["frame", "rectangle"]);
    expect(r.skipped).toEqual({ image: 1 });
  });
});
