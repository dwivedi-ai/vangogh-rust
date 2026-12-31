import type { ExportSetting, NodeId } from "@vangogh/engine";
import { Button, Dialog, DialogContent, toast } from "@vangogh/ui";
import { IconDownload } from "@vangogh/ui/icons";
import { useMemo, useState } from "react";
import { create } from "zustand";
import { errorMessage } from "../../api/queries";
import { docSnapshot } from "../doc/useFileSync";
import { download } from "../../lib/download";
import { exportLayer, safeFileName } from ".";
import { makeZip } from "./zip";

/*
 * Batch export (⇧⌘E, File ▸ Export…, TODO P3.9; Figma's "Export" dialog): every layer of the file
 * with export settings, grouped by page, checked by default. One file downloads as is; several
 * download as one zip named after the file.
 */

export const useExportDialog = create<{ open: boolean; show: () => void; close: () => void }>()((set) => ({
  open: false,
  show: () => set({ open: true }),
  close: () => set({ open: false }),
}));

interface Row {
  id: NodeId;
  name: string;
  page: string;
  settings: readonly ExportSetting[];
}

const summary = (s: readonly ExportSetting[]) => s.map((x) => `${x.format === "svg" || x.format === "pdf" ? "" : `${x.scale}x `}${x.format.toUpperCase()}${x.suffix ? ` ${x.suffix}` : ""}`).join(", ");

/** Layers with export settings, in page and layer order. */
function exportRows(): Row[] {
  const doc = docSnapshot().doc;
  if (!doc) return [];
  const rows: Row[] = [];
  for (const page of doc.pages()) {
    const pageName = doc.get(page)?.name ?? "Page";
    for (const id of doc.subtree(page)) {
      const n = doc.get(id);
      if (n && n.exports?.length && n.kind !== "page") rows.push({ id, name: n.name, page: pageName, settings: n.exports });
    }
  }
  return rows;
}

export function ExportDialog({ fileName }: { fileName: string }) {
  const open = useExportDialog((s) => s.open);
  const close = useExportDialog((s) => s.close);
  return (
    <Dialog open={open} onOpenChange={(o) => !o && close()}>
      {open ? <ExportDialogBody fileName={fileName} onDone={close} /> : null}
    </Dialog>
  );
}

function ExportDialogBody({ fileName, onDone }: { fileName: string; onDone: () => void }) {
  const rows = useMemo(exportRows, []);
  const [off, setOff] = useState<ReadonlySet<NodeId>>(new Set());
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const chosen = rows.filter((r) => !off.has(r.id));
  const files = chosen.reduce((n, r) => n + r.settings.length, 0);
  const pages = [...new Set(rows.map((r) => r.page))];

  const run = async () => {
    const doc = docSnapshot().doc;
    if (!doc || !files) return;
    setProgress({ done: 0, total: files });
    try {
      const out: { name: string; blob: Blob }[] = [];
      for (const r of chosen) {
        for (const s of r.settings) {
          out.push(await exportLayer(doc, r.id, s));
          setProgress({ done: out.length, total: files });
        }
      }
      if (out.length === 1) download(out[0]!.blob, out[0]!.name);
      else {
        const zip = makeZip(await Promise.all(out.map(async (f) => ({ name: f.name, data: new Uint8Array(await f.blob.arrayBuffer()) }))));
        download(zip, `${safeFileName(fileName, "Export")}.zip`);
      }
      toast({ tone: "success", title: out.length === 1 ? `Exported ${out[0]!.name}` : `Exported ${out.length} files`, icon: <IconDownload />, description: out.length === 1 ? undefined : "Downloaded as one ZIP." });
      onDone();
    } catch (err) {
      toast({ tone: "danger", title: "Export failed", description: errorMessage(err) });
      setProgress(null);
    }
  };

  const toggle = (id: NodeId) => setOff((s) => (s.has(id) ? new Set([...s].filter((x) => x !== id)) : new Set([...s, id])));
  const allOn = off.size === 0;

  return (
    <DialogContent
      title={rows.length ? "Export" : "Nothing to export yet"}
      icon={<IconDownload />}
      width={rows.length ? "medium" : "small"}
      description={rows.length ? "Multiple files download as one ZIP." : "Select a layer and use + in Export to choose a scale and format."}
      footer={
        rows.length ? (
          <>
            <Button variant="ghost" onClick={onDone} disabled={!!progress}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void run()} disabled={!files || !!progress} loading={!!progress}>
              {progress ? `Exporting ${progress.done} of ${progress.total}…` : files === 1 ? "Export 1 file" : `Export ${files} files`}
            </Button>
          </>
        ) : (
          <Button variant="primary" onClick={onDone}>
            Done
          </Button>
        )
      }
    >
      {rows.length === 0 ? null : (
        <div className="export-list" role="group" aria-label="Layers to export">
          <label className="export-list__row export-list__all">
            <input type="checkbox" checked={allOn} ref={(el) => {
                if (el) el.indeterminate = !allOn && off.size < rows.length;
              }} onChange={() => setOff(allOn ? new Set(rows.map((r) => r.id)) : new Set())} />
            <span>{allOn ? "Deselect all" : "Select all"}</span>
            <span className="u-muted">{rows.length === 1 ? "1 layer" : `${rows.length} layers`}</span>
          </label>
          {pages.map((p) => (
            <div key={p} className="export-list__page">
              {pages.length > 1 ? <div className="export-list__pagename">{p}</div> : null}
              {rows
                .filter((r) => r.page === p)
                .map((r) => (
                  <label key={r.id} className="export-list__row">
                    <input type="checkbox" checked={!off.has(r.id)} onChange={() => toggle(r.id)} aria-label={`Export ${r.name}`} />
                    <span className="u-truncate">{r.name}</span>
                    <span className="u-muted u-truncate">{summary(r.settings)}</span>
                  </label>
                ))}
            </div>
          ))}
        </div>
      )}
    </DialogContent>
  );
}
