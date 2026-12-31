import { fitListHeight, type FitBox } from "@vangogh/ui";
import { describe, expect, it } from "vitest";

/** Lays out a menu list as the CSS does: 3 px padding, children 4 apart; "r" a 32 px row, "s" a separator, "l" a label. */
function layout(spec: string, { pad = 3, gap = 4 } = {}) {
  const size = { r: 32, s: 1, l: 24 } as const;
  const boxes: FitBox[] = [];
  let y = pad;
  for (const c of spec) {
    const h = size[c as keyof typeof size];
    boxes.push({ top: y, bottom: y + h, row: c === "r" });
    y += h + gap;
  }
  return { boxes, pad, natural: y - gap + pad };
}

/** No element is cut by the list's clip edge: each ends above it or starts at or below it. */
const whole = (boxes: FitBox[], max: number) => boxes.every((b) => b.bottom <= max + 0.5 || b.top >= max - 0.5);
const rowsShown = (boxes: FitBox[], max: number) => boxes.filter((b) => b.row && b.bottom <= max + 0.5).length;

describe("fitListHeight (M-01 §6: at most 8 actionable rows, ending on a whole row)", () => {
  it("the editor main menu (rows, a separator, more rows, labels, separators) shows 8 whole rows", () => {
    // project · Quick actions | File Edit View Object Text Arrange Vector | Preferences Help
    const m = layout("rrsrrrrrrrsrr");
    const fit = fitListHeight({ rows: 8, ...m, room: 2000, lane: 16 });
    expect(fit.over).toBe(true);
    expect(rowsShown(m.boxes, fit.max)).toBe(8);
    expect(whole(m.boxes, fit.max)).toBe(true);
    const eighth = m.boxes.filter((b) => b.row)[7]!;
    expect(fit.max).toBe(eighth.bottom + m.pad);
  });

  it("labels and separators are extra, and the list never ends on one", () => {
    const m = layout("lrrsrrlrrrsrrlrr");
    const fit = fitListHeight({ rows: 8, ...m, room: 2000, lane: 16 });
    expect(rowsShown(m.boxes, fit.max)).toBe(8);
    expect(whole(m.boxes, fit.max)).toBe(true);
    const last = m.boxes.filter((b) => b.bottom <= fit.max + 0.5).at(-1)!;
    expect(last.row).toBe(true);
  });

  it("short of room, it shows fewer whole rows and keeps the cue lane free", () => {
    const m = layout("rrsrrlrrrrsrr");
    const room = 200;
    const fit = fitListHeight({ rows: 8, ...m, room, lane: 16 });
    expect(fit.over).toBe(true);
    expect(fit.max).toBeLessThanOrEqual(room - 16);
    expect(whole(m.boxes, fit.max)).toBe(true);
    expect(m.boxes.filter((b) => b.bottom <= fit.max + 0.5).at(-1)!.row).toBe(true);
  });

  it("padding wider than the gap never shows a sliver of the next row", () => {
    const m = layout("rrsrrrrrrrsrr", { pad: 8, gap: 2 });
    const fit = fitListHeight({ rows: 8, ...m, room: 2000, lane: 16 });
    expect(whole(m.boxes, fit.max)).toBe(true);
    expect(rowsShown(m.boxes, fit.max)).toBe(8);
  });

  it("a list that fits is left alone", () => {
    const m = layout("rrsrrr");
    expect(fitListHeight({ rows: 8, ...m, room: 2000, lane: 16 })).toEqual({ over: false, max: Infinity });
  });
});
