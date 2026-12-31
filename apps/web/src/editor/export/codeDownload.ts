import type { CodeAsset, GeneratedCode } from "@vangogh/engine";
import { imageAssetUrl } from "../../api/assets";
import { fetchFontFile } from "../../api/fonts";
import { safeFileName } from ".";
import { makeZip } from "./zip";

/** One downloaded file's name and bytes. */
export type DownloadFile = { name: string; data: Uint8Array };

async function assetBytes(fileId: string, asset: CodeAsset): Promise<Uint8Array> {
  const source = asset.source;
  if (source.kind === "font") {
    const font = await fetchFontFile(source);
    if (!font) throw new Error(`Font "${source.family}" is no longer installed. Reopen the code and try again.`);
    return font.bytes;
  }
  const res = await fetch(imageAssetUrl(fileId, null, source.hash));
  if (!res.ok) throw new Error(`An image of this file couldn't be read (${res.status}).`);
  return new Uint8Array(await res.arrayBuffer());
}

/**
 * What Download saves: the one code file as it is, or a zip of the code with the images and
 * font files it refers to, at the paths the code uses. Fails, naming the problem, when an image
 * or font can't be read (a download missing them would show differently).
 */
export async function codeDownload(fileId: string, code: GeneratedCode): Promise<{ name: string; blob: Blob }> {
  const enc = new TextEncoder();
  const files: DownloadFile[] = code.files.map((f) => ({ name: f.path, data: enc.encode(f.contents) }));
  const first = code.files[0];
  if (!first) throw new Error("There is no code to download.");
  if (files.length === 1 && !code.assets.length) {
    return { name: first.path, blob: new Blob([first.contents], { type: "text/plain" }) };
  }
  const assets = await Promise.all(code.assets.map(async (a) => ({ name: a.path, data: await assetBytes(fileId, a) })));
  return { name: `${safeFileName(first.path.replace(/\..*$/, ""), "Code")}.zip`, blob: makeZip([...files, ...assets]) };
}
