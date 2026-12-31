import { Button, Dialog, DialogContent, Input, toast } from "@vangogh/ui";
import { useState } from "react";
import { create } from "zustand";
import { api } from "../../api";
import { plural } from "../../lib/text";
import { activeSession } from "../doc/useFileSync";
import { refuseWhilePreviewing } from "../doc/versionPreview";
import { useEditor } from "../store";
import { importBody, type ImportPlan, type ModeFile } from "./tokensIO";
import { useVariablesView } from "./viewState";

/*
 * Import variables: one token file imports at once; several DTCG files (a file per mode, as
 * Figma's Export modes writes them) first ask which collection and mode each fills, guessed from
 * the file names (`theme.dark.tokens.json` → Theme / Dark). One undo step either way.
 */

interface ImportDialogState {
  plan: ImportPlan | null;
  show: (plan: ImportPlan) => void;
  hide: () => void;
}

export const useImportDialog = create<ImportDialogState>((set) => ({
  plan: null,
  show: (plan) => {
    if (plan.kind === "one") void runImport(plan);
    else set({ plan });
  },
  hide: () => set({ plan: null }),
}));

/** Import `plan` on this editing session; the view shows the first new collection. */
export async function runImport(plan: ImportPlan): Promise<boolean> {
  const session = activeSession();
  const fileId = useEditor.getState().fileId;
  const sid = session?.sessionId;
  if (!session || !fileId || sid == null) {
    toast({ tone: "warning", title: "Not connected", description: "Importing variables needs the connection to the vanGogh server." });
    return false;
  }
  // An earlier version on screen is read-only: the import would change the file people don't see.
  if (refuseWhilePreviewing()) return false;
  try {
    await session.settle(); // what the person did before lands first
    const out = await api.importTokens(fileId, sid, importBody(plan));
    session.noteHistory(out.canUndo, out.canRedo);
    if (out.collections[0]) useVariablesView.getState().setCollection(out.collections[0]);
    toast({
      tone: out.warnings.length ? "warning" : "success",
      title: `${out.label} into ${plural(out.collections.length, "collection")}`,
      description: out.warnings.length ? `Left out: ${out.warnings.slice(0, 3).join("; ")}${out.warnings.length > 3 ? "; …" : ""}` : undefined,
      duration: out.warnings.length ? 8000 : undefined,
    });
    return true;
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't import the variables", description: err instanceof Error ? err.message : String(err), duration: 10000 });
    return false;
  }
}

export function ImportTokensDialog() {
  const plan = useImportDialog((s) => s.plan);
  const hide = useImportDialog((s) => s.hide);
  return (
    <Dialog open={plan?.kind === "perMode"} onOpenChange={(o) => !o && hide()}>
      {plan?.kind === "perMode" ? <PerModeForm key={plan.files.map((f) => f.name).join("|")} files={plan.files} onDone={hide} /> : null}
    </Dialog>
  );
}

function PerModeForm({ files: initial, onDone }: { files: ModeFile[]; onDone: () => void }) {
  const [files, setFiles] = useState(initial);
  const [busy, setBusy] = useState(false);
  const update = (i: number, patch: Partial<ModeFile>) => setFiles((fs) => fs.map((f, j) => (j === i ? { ...f, ...patch } : f)));
  const blank = files.some((f) => !f.collection.trim() || !f.mode.trim());
  const pairs = files.map((f) => `${f.collection.trim()}\u0000${f.mode.trim()}`);
  const twice = pairs.some((p, i) => pairs.indexOf(p) !== i);
  const collections = new Set(files.map((f) => f.collection.trim()));
  const submit = async () => {
    setBusy(true);
    const ok = await runImport({ kind: "perMode", files });
    setBusy(false);
    if (ok) onDone();
  };
  return (
    <DialogContent
      title="Import variables"
      width="wide"
      description={`${plural(files.length, "file")} as ${plural(collections.size, "collection")}: each file fills one mode. A collection's first file is its default mode.`}
      footer={
        <>
          {twice ? <span className="tokimp__error">Two files fill the same mode.</span> : null}
          <Button variant="ghost" size="sm" onClick={onDone}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" disabled={busy || blank || twice} onClick={() => void submit()}>
            {busy ? "Importing…" : "Import"}
          </Button>
        </>
      }
    >
      <div className="tokimp" role="table" aria-label="Files">
        <div className="tokimp__row tokimp__row--head" role="row">
          <span role="columnheader">File</span>
          <span role="columnheader">Collection</span>
          <span role="columnheader">Mode</span>
        </div>
        {files.map((f, i) => (
          <div key={f.name} className="tokimp__row" role="row">
            <span className="tokimp__file u-truncate" role="cell" title={f.name}>
              {f.name}
            </span>
            <Input aria-label={`Collection of ${f.name}`} value={f.collection} onChange={(e) => update(i, { collection: e.target.value })} />
            <Input aria-label={`Mode of ${f.name}`} value={f.mode} onChange={(e) => update(i, { mode: e.target.value })} />
          </div>
        ))}
      </div>
    </DialogContent>
  );
}
