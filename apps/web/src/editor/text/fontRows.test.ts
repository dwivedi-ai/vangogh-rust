import { describe, expect, it } from "vitest";
import type { FontFamilyInfo, GoogleFontFamily } from "../../api/types";
import { categoryLabel, firstSelectable, fontRows, stepRow } from "./fontRows";

const installed: FontFamilyInfo[] = [
  { family: "Geist", styles: [], bundled: true },
  { family: "Inter", styles: [], bundled: false },
  { family: "Roboto", styles: [], bundled: false }, // downloaded before
];
const google: GoogleFontFamily[] = [
  { family: "Roboto", category: "sans-serif", styles: ["400"], installed: true },
  { family: "Open Sans", category: "sans-serif", styles: ["400"], installed: false },
  { family: "Lora", category: "serif", styles: ["400"], installed: false },
  { family: "Inter", category: "sans-serif", styles: ["400"], installed: false }, // installed on the system
];

describe("font picker rows (CAT.1)", () => {
  it("lists installed families, then the Google Fonts not downloaded yet", () => {
    const rows = fontRows(installed, google, "", false);
    expect(rows.map((r) => (r.kind === "header" || r.kind === "note" ? r.kind : `${r.kind}:${r.family}`))).toEqual([
      "font:Geist",
      "font:Inter",
      "font:Roboto",
      "header",
      "google:Open Sans",
      "google:Lora",
    ]);
    expect(rows[5]).toMatchObject({ category: "Serif" });
  });

  it("filters both sections; no header without Google matches or before the catalog loads", () => {
    expect(fontRows(installed, google, "lo", false).map((r) => r.kind)).toEqual(["header", "google"]);
    expect(fontRows(installed, google, "geist", false).map((r) => r.kind)).toEqual(["font"]);
    expect(fontRows(installed, null, "", false).map((r) => r.kind)).toEqual(["font", "font", "font"]);
  });

  it("leaves out Google families installed under a slightly different name", () => {
    const rows = fontRows([{ family: "LobsterTwo", styles: [], bundled: false }], [{ family: "Lobster Two", category: "display", styles: [], installed: false }, { family: "Lobster", category: "display", styles: [], installed: false }], "lob", false);
    expect(rows.map((r) => (r.kind === "header" ? "header" : `${r.kind}:${"family" in r ? r.family : ""}`))).toEqual(["font:LobsterTwo", "header", "google:Lobster"]);
  });

  it("says when downloads need a connection", () => {
    const rows = fontRows(installed, google, "", true);
    expect(rows.slice(3, 5)).toEqual([{ kind: "header", label: "Google Fonts" }, { kind: "note", text: "Downloads need an internet connection." }]);
  });

  it("keyboard steps skip the header and the note", () => {
    const rows = fontRows(installed, google, "", true);
    expect(stepRow(rows, 2, 1)).toBe(5); // Roboto → Open Sans, over the header and the note
    expect(stepRow(rows, 5, -1)).toBe(2);
    expect(stepRow(rows, 0, -1)).toBe(0);
    expect(stepRow(rows, 0, 12)).toBe(6); // clamped to the last font
    expect(firstSelectable(fontRows(installed, google, "lo", false))).toBe(1);
  });

  it("names the catalog's categories", () => {
    expect(categoryLabel("sans-serif")).toBe("Sans serif");
    expect(categoryLabel("monospace")).toBe("Monospace");
    expect(categoryLabel("blackletter")).toBe("Blackletter");
  });
});
