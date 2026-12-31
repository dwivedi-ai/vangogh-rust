/** Save `blob` as a download named `name` (the browser's Save, without navigating). */
export function download(blob: Blob, name: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  // Revoke after the browser has started the download.
  setTimeout(() => URL.revokeObjectURL(url), 2000);
}

/** Save text as a file. */
export const downloadText = (name: string, text: string, type: string) => download(new Blob([text], { type }), name);
