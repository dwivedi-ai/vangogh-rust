import { toast } from "@vangogh/ui";
import { imageAssetUrl } from "../../api/assets";
import { partitionChips, useEditor } from "../store";
import { draftKey, type ContextChip } from "./chips";
import { useComposerDraft, type ComposerImage } from "./composerImages";

// On navigation only. No shared browser preferences, request credentials, pending
// submissions, object URLs or inline image data. A restored draft is never sent.
let key: string;

export function freshDraft(project: string | null, file: string) {
  const owner = draftKey(project, file, null);
  const { drafts, images } = useComposerDraft.getState();
  return !!drafts[owner] || images.some(i => i.owner === owner) ||
    useEditor.getState().draftChips.some(c => c.owner === owner);
}

function save(event?: Event) {
  const { drafts, images } = useComposerDraft.getState();
  const { draftChips, parkedChips } = useEditor.getState();
  const chips = [...draftChips, ...parkedChips];
  const empty = !chips.length && !images.length && !Object.keys(drafts).length;
  try {
    if (empty) return sessionStorage.removeItem(key);
    const stored = images.filter(i => i.hash && !i.failed).map(({ owner, name, hash }) => ({ owner, name, hash }));
    // Replace atomically. Let this browser enforce its actual per-tab quota.
    sessionStorage.setItem(key, JSON.stringify({ drafts, chips, images: stored, incomplete: stored.length !== images.length }));
  } catch {
    if (empty) return;
    event?.preventDefault();
    toast({ title: "Tab storage unavailable. Copy unsent messages before leaving.", tone: "warning" });
  }
}

type Snapshot = {
  drafts: ReturnType<typeof useComposerDraft.getState>["drafts"];
  images: Pick<ComposerImage, "name" | "owner" | "hash">[];
  chips: ContextChip[];
  incomplete: boolean;
};

export function bindDraftRecovery(root: string) {
  const next = "vangogh.tabDrafts." + root;
  if (key === next) return;
  if (key) {
    save();
    useComposerDraft.getState().clear();
    useEditor.getState().clearChips();
  } else {
    // Warn while the user can still stay. Mobile browsers may only fire pagehide.
    window.addEventListener("beforeunload", save);
    window.addEventListener("pagehide", save);
  }
  key = next;
  try {
    const raw = sessionStorage.getItem(key);
    if (!raw) return;
    sessionStorage.removeItem(key);
    const { drafts, chips, images, incomplete }: Snapshot = JSON.parse(raw);
    for (const [owner, draft] of Object.entries(drafts)) {
      if (typeof draft.text !== "string" || !["attached", "page", "selection"].includes(draft.scope)) throw Error();
      const h = draft.handoff;
      if (!h) continue;
      if (JSON.parse(owner)[2] !== null || !h.from?.id || typeof h.from.id !== "string" || typeof h.from.name !== "string" ||
        (h.note !== null && typeof h.note !== "string")) throw Error();
      if (h.text === null) {
        h.text = "";
        h.note = "Summary interrupted. Write a handoff or dismiss it to start fresh.";
      } else if (typeof h.text !== "string") throw Error();
    }
    const parkedChips = chips.map(({ owner, kind, label, nodeId }, i) => {
      if (!owner || !JSON.parse(owner)[0] || typeof label !== "string" || (nodeId != null && typeof nodeId !== "string")) throw Error();
      return { owner, kind, label, nodeId, id: "restored-" + i };
    });
    const restored = images.map(({ owner, name, hash }, i) => {
      const file = owner && JSON.parse(owner)[1];
      if (typeof file !== "string" || typeof name !== "string" || !hash || !/^[a-f0-9]{64}$/.test(hash)) throw Error();
      return { owner, name, hash, key: "restored-" + i, url: imageAssetUrl(file, null, hash), failed: false };
    });
    const st = useEditor.getState();
    useEditor.setState(partitionChips(st.projectId, [...parkedChips, ...st.draftChips, ...st.parkedChips]));
    useComposerDraft.setState(s => ({ drafts: { ...drafts, ...s.drafts }, images: [...restored, ...s.images] }));
    // Workspace access can resolve after the file's last session was adopted.
    if (st.fileId && !st.sessionByFile[st.fileId] && freshDraft(st.projectId, st.fileId)) {
      useEditor.setState({ activeSessionId: null, sessionSettled: true });
    }
    if (incomplete) toast({ title: "Reattach unfinished image uploads before sending", tone: "warning" });
  } catch {
    toast({ title: "Couldn't recover unsent messages in this tab", tone: "warning" });
  }
}
