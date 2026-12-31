/*
 * Decodes image paints for the Skia canvas off the main thread (P3.4c): fetch, decode, scale down
 * to at most `max` px a side, and hand back RGBA pixels (straight alpha, like `ImageData`).
 */

export interface DecodeRequest {
  id: number;
  url: string;
  max: number;
}

export type DecodeResult = { id: number; ok: true; width: number; height: number; pixels: ArrayBuffer } | { id: number; ok: false; error: string };

self.onmessage = async (e: MessageEvent<DecodeRequest>) => {
  const { id, url, max } = e.data;
  try {
    const res = await fetch(url);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const bmp = await createImageBitmap(await res.blob());
    const k = Math.min(1, max / Math.max(bmp.width, bmp.height));
    const width = Math.max(1, Math.round(bmp.width * k));
    const height = Math.max(1, Math.round(bmp.height * k));
    const g = new OffscreenCanvas(width, height).getContext("2d")!;
    g.drawImage(bmp, 0, 0, width, height);
    bmp.close();
    const pixels = g.getImageData(0, 0, width, height).data.buffer;
    (self as unknown as Worker).postMessage({ id, ok: true, width, height, pixels } satisfies DecodeResult, [pixels]);
  } catch (err) {
    (self as unknown as Worker).postMessage({ id, ok: false, error: String(err) } satisfies DecodeResult);
  }
};
