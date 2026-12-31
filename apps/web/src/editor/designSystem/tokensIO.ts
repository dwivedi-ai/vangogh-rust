import type { TokenFormat } from "@vangogh/engine";
import type { TokenImportBody } from "../../api/types";

/*
 * Token files in and out of the Local variables view (P5.7.2; docs/api § Design system): the
 * server's `POST …/tokens/import` (one undo step of this editing session) and
 * `GET …/tokens/export` (a file to download).
 */

export const EXPORT_FORMATS: readonly { format: TokenFormat; label: string; hint: string }[] = [
  { format: "dtcg", label: "Design tokens (DTCG)", hint: ".tokens.json" },
  { format: "figma", label: "Figma variables JSON", hint: ".json" },
  { format: "css", label: "CSS variables", hint: ".css" },
  { format: "tailwind4", label: "Tailwind v4 theme", hint: ".css" },
  { format: "tailwind3", label: "Tailwind v3 config", hint: ".js" },
  { format: "swift", label: "SwiftUI", hint: ".swift" },
  { format: "compose", label: "Jetpack Compose", hint: ".kt" },
];

/** A token file picked for import, read as text. */
export interface PickedFile {
  name: string;
  text: string;
}

/** One file of a DTCG file-per-mode import: which collection and mode it fills. */
export interface ModeFile extends PickedFile {
  collection: string;
  mode: string;
}

export type ImportPlan =
  | { kind: "one"; format: "dtcg" | "figma" | "css"; file: PickedFile }
  | { kind: "perMode"; files: ModeFile[] };

const title = (s: string) => s.replace(/[-_]+/g, " ").replace(/\b\w/g, (c) => c.toUpperCase()).trim();

/**
 * Collection and mode from a token file's name: `theme.dark.tokens.json` → Theme / Dark,
 * `primitives.tokens.json` → Primitives / Mode 1 (the name a collection's first mode gets).
 */
export function guessCollectionMode(fileName: string): { collection: string; mode: string } {
  const stem = fileName.replace(/\.(tokens\.)?json$/i, "");
  const [collection = stem, mode] = stem.split(".");
  return { collection: title(collection) || "Collection", mode: mode ? title(mode) : "Mode 1" };
}

/** The format of one file: CSS by its extension, Figma's variables JSON by its shape, else DTCG. */
function formatOf(file: PickedFile): "dtcg" | "figma" | "css" {
  if (/\.css$/i.test(file.name)) return "css";
  return /"variableCollections"\s*:/.test(file.text) ? "figma" : "dtcg";
}

/** How to import the picked files: one file as it is; several JSON files as DTCG, a file per mode. */
export function planImport(files: readonly PickedFile[]): ImportPlan | { error: string } {
  if (!files.length) return { error: "Choose a token file." };
  if (files.length === 1) return { kind: "one", format: formatOf(files[0]!), file: files[0]! };
  const odd = files.find((f) => formatOf(f) !== "dtcg");
  if (odd) return { error: `${odd.name} isn't a DTCG file. Several files import as DTCG, one file per mode; import CSS or Figma JSON on its own.` };
  return { kind: "perMode", files: files.map((f) => ({ ...f, ...guessCollectionMode(f.name) })) };
}

/** The import request's body for a plan. */
export function importBody(plan: ImportPlan): TokenImportBody {
  return plan.kind === "one"
    ? { format: plan.format, text: plan.file.text }
    : { format: "dtcg", files: plan.files.map((f) => ({ collection: f.collection.trim(), mode: f.mode.trim(), json: f.text })) };
}

/** Save `text` as a download named `filename`. */
export function download(filename: string, text: string, mediaType: string): void {
  const url = URL.createObjectURL(new Blob([text], { type: mediaType }));
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
