const enc = encodeURIComponent;

export function libraryThumbnailUrl(fileId: string, node: string, version: number, fonts?: string) {
  return `/api/libraries/${enc(fileId)}/thumbnail?node=${enc(node)}&v=${version}${fonts ? `-${enc(fonts)}` : ""}`;
}

export function imageAssetUrl(fileId: string, versionId: string | null, hash: string) {
  const file = enc(fileId);
  return versionId ? `/api/files/${file}/versions/${versionId}/images/${hash}` : `/api/files/${file}/blobs/${hash}`;
}

export function projectAssetUrl(projectId: string, asset: string, hash: string) {
  return `/api/projects/${enc(projectId)}/assets/${enc(asset)}/preview?hash=${enc(hash)}`;
}

/** Text is loaded only on explicit preview. Never infer a URL from the asset body. */
export async function previewAssetText(project: string, asset: string, hash: string) {
  const result = await fetch(projectAssetUrl(project, asset, hash));
  if (!result.ok || !result.headers.get("content-type")?.startsWith("text/plain")) {
    throw new Error("Text preview unavailable. Check the retained revision.");
  }
  return result.text();
}

export function blobUrlsIn(svg: string): string[] {
  const urls = svg.matchAll(/<image\b[^>]*\bhref="(\/api\/files\/[^/"\s]+\/(?:blobs|versions\/[^/"\s]+\/images)\/[0-9a-f]{64})"/g);
  return [...new Set(Array.from(urls, (match) => match[1]!))];
}
