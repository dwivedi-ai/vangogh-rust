import type { UsedFont } from "@vangogh/engine";
import type { FontCatalog } from "./types";

/** Match the renderer's eq_ignore_ascii_case without changing authored names. */
export const fontKey = (family: string) => family.replace(/[A-Z]/g, (c) => c.toLowerCase());

export const installedFamilies = (catalog: FontCatalog) => new Set(catalog.families.map((f) => fontKey(f.family)));

function fontRequest(path: "file" | "fallback", params: Record<string, string>, revision?: string, signal?: AbortSignal) {
  const query = new URLSearchParams(params);
  if (revision) query.set("revision", revision);
  const url = `/api/fonts/${path}?${query}`;
  return signal ? fetch(url, { signal }) : fetch(url);
}

/** During catalog warmup the server can resolve a face without enumerating every other family. */
export async function fetchFontFile(face: UsedFont, revision?: string, signal?: AbortSignal) {
  const res = await fontRequest("file", {
    family: face.family, weight: String(face.weight), italic: String(face.italic), optional: "true",
  }, revision, signal);
  if (res.status === 204 || res.status === 404) return null;
  if (!res.ok) throw new Error(`Font request failed (${res.status})`);
  const bytes = new Uint8Array(await res.arrayBuffer());
  // A zero length is WASM's permanent "not installed" sentinel for this catalog.
  if (!bytes.length) throw new Error("Empty font file");
  return {
    bytes,
    index: Number(res.headers.get("x-font-index") ?? 0),
    managed: res.headers.get("x-font-managed") === "true",
  };
}

/** The server inspects at most 256 Unicode code points per fallback request. */
export async function fetchFallbackFonts(text: string, revision?: string, signal?: AbortSignal): Promise<(UsedFont & { locale: string })[]> {
  const chars = Array.from(text);
  const result = new Map<string, UsedFont & { locale: string }>();
  for (let start = 0; start < chars.length; start += 256) {
    const res = await fontRequest("fallback", { text: chars.slice(start, start + 256).join("") }, revision, signal);
    if (!res.ok) throw new Error(`Font fallback request failed (${res.status})`);
    for (const face of await res.json()) {
      result.set(JSON.stringify([fontKey(face.family), face.weight, face.italic, face.locale]), face);
    }
  }
  return [...result.values()];
}
