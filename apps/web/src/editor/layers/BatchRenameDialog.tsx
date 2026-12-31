import type { DocMirror, NodeId } from "@vangogh/engine";
import { Button, Dialog, DialogContent, Field, Input, NumberInput } from "@vangogh/ui";
import { IconArrowRight, IconRenameField } from "@vangogh/ui/icons";
import { useEffect, useId, useMemo, useState } from "react";
import { create } from "zustand";
import { renamed } from "./batchRename";
import { run } from "../doc/actions";
import { docSnapshot } from "../doc/useFileSync";

/*
 * Rename several layers at once (⌘R with more than one selected, P3.8): "Rename to" with $& and
 * $n tokens, an optional "Match", a start number, and a live preview — one `node.renameMany`.
 */

export const useBatchRename = create<{
  ids: NodeId[] | null;
  /** One layer to rename in place in the Layers panel (⌘R with one selected). */
  inline: NodeId | null;
  open: (ids: NodeId[]) => void;
  close: () => void;
  renameInline: (id: NodeId | null) => void;
}>((set) => ({
  ids: null,
  inline: null,
  open: (ids) => set({ ids }),
  close: () => set({ ids: null }),
  renameInline: (inline) => set({ inline }),
}));

/** ⌘R: rename the selection — in place for one layer, the batch dialog for several. */
export function renameSelection(ids: readonly NodeId[], showLayers: () => void): void {
  if (ids.length > 1) useBatchRename.getState().open([...ids]);
  else if (ids.length === 1) {
    showLayers();
    useBatchRename.getState().renameInline(ids[0]!);
  }
}

/** Layers in the order the panel lists them (top to bottom, depth first). */
function panelOrder(doc: Pick<DocMirror, "children" | "pageOf">, ids: readonly NodeId[]): NodeId[] {
  const want = new Set(ids);
  const out: NodeId[] = [];
  const walk = (id: NodeId) => {
    if (want.has(id)) out.push(id);
    const kids = doc.children(id);
    for (let i = kids.length - 1; i >= 0; i--) walk(kids[i]!);
  };
  const pages = new Set(ids.map((id) => doc.pageOf(id)).filter((p): p is NodeId => !!p));
  for (const p of pages) walk(p);
  return out.length === ids.length ? out : [...ids];
}

export function BatchRenameDialog() {
  const ids = useBatchRename((s) => s.ids);
  const close = useBatchRename((s) => s.close);
  const uid = useId();
  const [match, setMatch] = useState("");
  const [to, setTo] = useState("$&");
  const [start, setStart] = useState(1);
  useEffect(() => {
    if (ids) {
      setMatch("");
      setTo("$&");
      setStart(1);
    }
  }, [ids]);
  const doc = docSnapshot().doc;
  const ordered = useMemo(() => (ids && doc ? panelOrder(doc, ids) : []), [ids, doc]);
  const names = ordered.map((id) => doc?.get(id)?.name ?? "");
  const next = renamed(names, { match, to, start });
  const changes = ordered.map((id, i) => ({ id, from: names[i]!, to: next[i]!.trim() })).filter((c) => c.to && c.to !== c.from);
  const empty = next.some((n) => !n.trim());
  const apply = () => {
    if (!changes.length || empty) return;
    void run({ command: "node.renameMany", args: { renames: changes.map((c) => ({ id: c.id, name: c.to })) } });
    close();
  };

  return (
    <Dialog open={!!ids} onOpenChange={(o) => !o && close()}>
      <DialogContent
        title={`Rename ${ordered.length} layers`}
        icon={<IconRenameField />}
        width="medium"
        footer={
          <>
            <Button variant="ghost" onClick={close}>
              Cancel
            </Button>
            <Button variant="primary" disabled={!changes.length || empty} onClick={apply}>
              Rename
            </Button>
          </>
        }
      >
        <form
          className="brename"
          onSubmit={(e) => {
            e.preventDefault();
            apply();
          }}
        >
          <div className="brename__fields">
            <Field label="Match" htmlFor={`${uid}-match`}>
              <Input id={`${uid}-match`} value={match} onChange={(e) => setMatch(e.target.value)} placeholder="Whole name" aria-label="Match" />
            </Field>
            <Field label="Rename to" htmlFor={`${uid}-to`}>
              <Input id={`${uid}-to`} autoFocus data-autofocus value={to} onChange={(e) => setTo(e.target.value)} aria-label="Rename to" />
            </Field>
            <div className="bui-field">
              <span className="bui-field__label" aria-hidden="true">Start at</span>
              <NumberInput ariaLabel="Start number" label="" value={start} min={0} precision={0} onChange={(v) => setStart(Math.max(0, Math.round(v)))} />
            </div>
          </div>
          <p className="u-muted">Use $&amp; for the current name, $n for a number, or $nn and $nnn to pad it.</p>
          <ol className="brename__preview" aria-label="Preview">
            {ordered.slice(0, 6).map((id, i) => (
              <li key={id}>
                <span className="u-truncate u-muted">{names[i]}</span>
                <IconArrowRight aria-hidden="true" />
                <span className="u-truncate" data-same={next[i] === names[i] || undefined}>
                  {next[i]?.trim() || "(empty)"}
                </span>
              </li>
            ))}
            {ordered.length > 6 ? <li className="u-muted">and {ordered.length - 6} more</li> : null}
          </ol>
          <button type="submit" hidden />
        </form>
      </DialogContent>
    </Dialog>
  );
}
