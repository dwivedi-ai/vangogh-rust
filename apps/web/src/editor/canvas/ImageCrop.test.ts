import { describe, expect, it } from "vitest";
import { withAdjustment } from "../paint/ImageAdjustments";
import type { ImagePaint } from "../paint/images";
import { cropImageRect, cropOf, imageFillIndex, movePicture, resizeBox, toCropMode } from "./ImageCrop";

const photo: ImagePaint = { type: "image", hash: "a".repeat(64), width: 400, height: 200, scaleMode: "fill", scale: 1, opacity: 1, visible: true };

describe("crop mode (P3.4a)", () => {
  it("starts from what Fill shows and finds the whole picture around the box", () => {
    const p = toCropMode(photo, 100, 100);
    expect(p.scaleMode).toBe("crop");
    expect(p.crop).toEqual({ x: 0.25, y: 0, w: 0.5, h: 1 });
    expect(cropImageRect(p, 100, 100)).toEqual({ x: -50, y: 0, w: 200, h: 100 });
  });

  it("moves the picture under the box, never past its edges", () => {
    const img = { x: -50, y: 0, w: 200, h: 100 };
    expect(movePicture(img, { x: 30, y: 10 }, 100, 100)).toEqual({ x: -20, y: 0, w: 200, h: 100 });
    expect(movePicture(img, { x: 999, y: 0 }, 100, 100).x).toBe(0);
    expect(movePicture(img, { x: -999, y: 0 }, 100, 100).x).toBe(-100);
  });

  it("resizes the box inside the picture; corners keep the aspect unless free", () => {
    const img = { x: -50, y: 0, w: 200, h: 100 };
    const box = { x: 0, y: 0, w: 100, h: 100 };
    expect(resizeBox(box, 1, 0, { x: 20, y: 0 }, img, false)).toEqual({ x: 0, y: 0, w: 120, h: 100 });
    expect(resizeBox(box, 1, 0, { x: 999, y: 0 }, img, false).w).toBe(150);
    expect(resizeBox(box, 1, 1, { x: -20, y: -5 }, img, false)).toEqual({ x: 0, y: 0, w: 80, h: 80 });
    expect(resizeBox(box, 1, 1, { x: -20, y: -5 }, img, true)).toEqual({ x: 0, y: 0, w: 80, h: 95 });
    expect(cropOf(img, { x: 0, y: 0, w: 80, h: 80 })).toEqual({ x: 0.25, y: 0, w: 0.4, h: 0.8 });
  });

  it("finds the image fill to crop", () => {
    expect(imageFillIndex([photo, { type: "solid", color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }])).toBe(0);
    expect(imageFillIndex([{ ...photo, visible: false }])).toBe(-1);
  });
});

describe("image adjustments (P3.4b)", () => {
  it("set one value and drop all-zero adjustments", () => {
    const p = withAdjustment(photo, "exposure", 0.4);
    expect(p.filters).toEqual({ exposure: 0.4 });
    expect(withAdjustment(p, "exposure", 0).filters).toBeUndefined();
  });
});
