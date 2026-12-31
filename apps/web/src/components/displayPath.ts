import { toast } from "@vangogh/ui";

/**
 * A folder path short enough to recognise at a glance: the home folder as `~`, and only the last
 * two folders of a deep path (`…/root/workspace`). Show the full path on hover and in Copy path.
 */
export function shortPath(path: string): string {
  const sep = path.includes("\\") && !path.includes("/") ? "\\" : "/";
  const home = /^(?:\/home\/[^/]+|\/Users\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)(?=$|[/\\])/.exec(path);
  const rest = home ? path.slice(home[0].length) : path;
  const parts = rest.split(sep).filter(Boolean);
  const head = home ? "~" : rest.startsWith(sep) ? "" : undefined;
  if (parts.length > 3) return ["…", ...parts.slice(-2)].join(sep);
  if (head === undefined) return parts.join(sep);
  return [head, ...parts].join(sep) || sep;
}

/** The last folder of a path, for a compact label. */
export function folderName(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).at(-1) ?? path;
}

/** Copy a folder path, with the outcome as a toast. */
export async function copyPath(path: string) {
  try {
    await navigator.clipboard.writeText(path);
    toast({ title: "Workspace path copied", tone: "success" });
  } catch {
    toast({ title: "Couldn’t copy the path", description: "Select the folder path and copy it manually.", tone: "warning" });
  }
}
