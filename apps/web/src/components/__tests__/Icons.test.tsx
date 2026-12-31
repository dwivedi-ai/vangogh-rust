import * as icons from "@vangogh/ui/icons";
import { IconMove, IconMoveFilled, IconSearch, type VgIcon } from "@vangogh/ui/icons";
import { render } from "@testing-library/react";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const repo = join(__dirname, "../../../../..");
// Every master by its Atelier name (without `Icon/`): the components the package exports.
const byName = new Map(Object.values(icons).filter((v): v is VgIcon => typeof v === "function" && "iconName" in v).map((icon) => [icon.iconName, icon]));
const names = [...byName.keys()];

function svgOf(element: React.ReactElement) {
  const { container } = render(element);
  const svg = container.querySelector("svg");
  if (!svg) throw new Error("no svg");
  return svg;
}

describe("I-01 and I-02 icons", () => {
  it("has all 300 masters (I-01's 290 and I-02's 10), each drawn in the 24-unit box", () => {
    expect(names).toHaveLength(300);
    for (const name of names) {
      const Icon = byName.get(name)!;
      const svg = svgOf(<Icon />);
      expect(svg.getAttribute("viewBox"), name).toBe("0 0 24 24");
      expect(svg.getAttribute("stroke"), name).toBe("currentColor");
      expect(svg.getAttribute("fill"), name).toBe("none");
      expect(svg.getAttribute("stroke-linecap"), name).toBe("round");
      expect(svg.getAttribute("stroke-linejoin"), name).toBe("round");
      expect(svg.getAttribute("class"), name).toBe(`vg-icon vg-icon-${name.replace(/\//g, "-")}`);
      expect(svg.querySelectorAll("path").length, name).toBeGreaterThan(0);
      expect(Icon.iconName).toBe(name);
    }
  });

  it("matches the exported SVG masters path for path", () => {
    const dir = join(repo, "packages/ui/src/icons/svg");
    const files = readdirSync(dir).filter((f) => f.endsWith(".svg"));
    expect(files).toHaveLength(names.length);
    for (const name of names) {
      const source = readFileSync(join(dir, name.replace(/\//g, "-") + ".svg"), "utf8");
      const expected = [...source.matchAll(/<path d="([^"]+)"/g)].map((m) => m[1]);
      const Icon = byName.get(name)!;
      const drawn = [...svgOf(<Icon />).querySelectorAll("path")].map((p) => p.getAttribute("d"));
      expect(drawn, name).toEqual(expected);
    }
  });

  it("paints solid variants with the text colour", () => {
    const path = svgOf(<IconMoveFilled />).querySelector("path")!;
    expect(path.getAttribute("fill")).toBe("currentColor");
    expect(path.getAttribute("stroke")).toBe("none");
    expect(path.getAttribute("fill-rule")).toBe("evenodd");
    expect(svgOf(<IconMove />).querySelector("path")!.getAttribute("fill")).toBeNull();
  });

  it("takes lucide's props", () => {
    // No size: CSS sizes the box (the container, else --ui-icon); the master weight is 2.
    let svg = svgOf(<IconSearch />);
    expect(svg.hasAttribute("width")).toBe(false);
    expect(svg.getAttribute("stroke-width")).toBe("2");
    expect(svg.getAttribute("aria-hidden")).toBe("true");
    // A numeric size gets the I-01 optical weight; an explicit strokeWidth wins.
    svg = svgOf(<IconSearch size={20} />);
    expect([svg.getAttribute("width"), svg.getAttribute("height"), svg.getAttribute("stroke-width")]).toEqual(["20", "20", "1.8"]);
    expect(svgOf(<IconSearch size={20} strokeWidth={1.5} />).getAttribute("stroke-width")).toBe("1.5");
    expect(svgOf(<IconSearch size={12} strokeWidth={1} absoluteStrokeWidth />).getAttribute("stroke-width")).toBe("2");
    // Colour, classes, aria and other SVG attributes pass through.
    svg = svgOf(<IconMoveFilled color="red" className="tb-ico" aria-label="Move" data-x="1" />);
    expect(svg.getAttribute("stroke")).toBe("red");
    expect(svg.querySelector("path")!.getAttribute("fill")).toBe("red");
    expect(svg.getAttribute("class")).toBe("vg-icon vg-icon-move-filled tb-ico");
    expect(svg.getAttribute("aria-label")).toBe("Move");
    expect(svg.hasAttribute("aria-hidden")).toBe(false);
    expect(svg.getAttribute("data-x")).toBe("1");
  });
});

describe("lucide-react is gone", () => {
  it("is imported nowhere and is no dependency", () => {
    const pkg = "lucide" + "-react";
    const mentions: string[] = [];
    for (const root of ["apps/web/src", "apps/web/e2e", "apps/web/scripts", "packages/ui/src", "packages/ui/scripts"]) {
      const dir = join(repo, root);
      for (const file of readdirSync(dir, { recursive: true }) as string[]) {
        if (file.includes("node_modules") || !/\.(tsx?|mjs|js)$/.test(file)) continue;
        if (new RegExp(`["'\`]${pkg}["'\`/]`).test(readFileSync(join(dir, file), "utf8"))) mentions.push(`${root}/${file}`);
      }
    }
    expect(mentions).toEqual([]);
    for (const manifest of ["apps/web/package.json", "packages/ui/package.json"]) {
      const json = JSON.parse(readFileSync(join(repo, manifest), "utf8"));
      for (const key of ["dependencies", "devDependencies", "peerDependencies"]) expect(json[key]?.[pkg], manifest).toBeUndefined();
    }
  });
});
