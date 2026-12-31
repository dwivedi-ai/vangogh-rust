/** A reference attached to an AI prompt (docs/16 § Concepts: context chip). */
type ChipKind = "element" | "screen" | "token" | "comment" | "file";

export interface ContextChip {
  id: string;
  owner?: string;
  kind: ChipKind;
  label: string;
  nodeId?: string;
}


/** Node IDs can repeat in different files, including files in the same project. */
export const draftKey = (project: string | null, file: string | null, session: string | null) => JSON.stringify([project, file, session]);
