/** Use the saved version on Home and Screens. Editor thumbnails track unsaved changes too. */
export function thumbnailUrl(fileId: string, node: string, version?: string | null, live = false) {
  const url = `/api/files/${encodeURIComponent(fileId)}/thumbnail?node=${encodeURIComponent(node)}`;
  if (live) return `${url}&live=true&v=${version ?? ""}`;
  return version ? `${url}&v=${version}` : url;
}

export function proposalThumbnailUrl(file: string, proposal: string, v: string, node?: string, screen = false) {
  const query = new URLSearchParams({ proposal, v });
  if (node) query.set("node", node);
  if (screen) query.set("screen", "true");
  return `/api/files/${encodeURIComponent(file)}/thumbnail?${query}`;
}
