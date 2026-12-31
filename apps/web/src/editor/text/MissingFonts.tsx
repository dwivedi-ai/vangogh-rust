import { ROOT_ID, type DocMirror } from "@vangogh/engine";
import { Button, Dialog, DialogContent, toast } from "@vangogh/ui";
import { IconArrowRight, IconRotate, IconText, IconWarning } from "@vangogh/ui/icons";
import { useMemo, useState } from "react";
import { fontKey, installedFamilies } from "../../api/fonts";
import { errorMessage, useFonts, useRescanFonts } from "../../api/queries";
import { exec } from "../doc/actions";
import { useDoc } from "../doc/useFileSync";
import { FontPicker } from "./TypographySection";

/*
 * Missing fonts (docs/09): families used by the file's text that this computer doesn't have.
 * They draw with a fallback but keep their names, so installing the font
 * restores them. The top bar shows a warning; its dialog maps each missing family to an installed
 * one in one undoable step (`text.replaceFonts`).
 */

/** Families used by text layers (base styles and styled ranges) → how many layers use each. */
export function usedFamilies(doc: DocMirror): Map<string, number> {
  const out = new Map<string, number>();
  for (const id of doc.subtree(ROOT_ID)) {
    const t = doc.get(id)?.text;
    if (!t) continue;
    const fams = new Set([t.fontFamily, ...(t.runs ?? []).flatMap((r) => (r.style.fontFamily ? [r.style.fontFamily] : []))]);
    for (const f of fams) out.set(f, (out.get(f) ?? 0) + 1);
  }
  return out;
}

type Missing = { family: string; layers: number };

/** Keep the authored spelling for text.replaceFonts, including in styled ranges. */
export function missingFamilies(used: Map<string, number>, installed: ReadonlySet<string> | undefined): Missing[] {
  if (!installed) return [];
  return [...used]
    .filter(([f]) => !installed.has(fontKey(f)))
    .map(([family, layers]) => ({ family, layers }))
    .sort((a, b) => a.family.localeCompare(b.family));
}

/** Top-bar warning + dialog; renders nothing when every font is installed. */
export function MissingFontsButton() {
  const fonts = useFonts();
  const installed = useMemo(() => fonts.data && installedFamilies(fonts.data), [fonts.data]);
  const doc = useDoc((s) => s.doc);
  const textRevision = useDoc((s) => s.doc?.textRevision);
  const ready = !!installed;
  const used = useMemo(() => doc && ready ? usedFamilies(doc) : null, [doc, textRevision, ready]);
  const missing = useMemo(() => used ? missingFamilies(used, installed) : [], [used, installed]);
  return installed && missing.length ? <MissingFontsWarning missing={missing} installed={installed} /> : null;
}

function MissingFontsWarning({ missing, installed }: { missing: Missing[]; installed: ReadonlySet<string> }) {
  const [open, setOpen] = useState(false);
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <button type="button" className="topbar__missing" onClick={() => setOpen(true)} aria-label={`${missing.length} missing ${missing.length === 1 ? "font" : "fonts"}`}>
        <IconWarning aria-hidden />
        <span>{missing.length === 1 ? "Missing font" : `${missing.length} missing fonts`}</span>
      </button>
      {open ? <MissingFontsDialog missing={missing} installed={installed} onDone={() => setOpen(false)} /> : null}
    </Dialog>
  );
}

function MissingFontsDialog({ missing, installed, onDone }: { missing: Missing[]; installed: ReadonlySet<string>; onDone: () => void }) {
  const [choices, setChoices] = useState(() => new Map<string, string>());
  const selected = (family: string) => {
    const to = choices.get(family);
    return to && installed.has(fontKey(to)) ? to : null;
  };
  const fonts = missing.flatMap(({ family: from }) => {
    const to = selected(from);
    return to ? [{ from, to }] : [];
  });
  const [busy, setBusy] = useState(false);
  const rescan = useRescanFonts();
  const rescanFonts = () =>
    rescan.mutate(undefined, {
      // Found fonts drop out of `missing`; when none is left the dialog closes with the warning.
      onSuccess: (data) => {
        const available = installedFamilies(data);
        const found = missing.filter((m) => available.has(fontKey(m.family))).length;
        toast(found ? { tone: "success", title: found === missing.length ? "All fonts found" : `Found ${found} of ${missing.length} fonts` } : { tone: "info", title: "Still missing", description: "Install the fonts for every user or just you, then rescan." });
      },
      onError: (err) => toast({ tone: "danger", title: "Couldn't rescan fonts", description: errorMessage(err) }),
    });
  const replace = async () => {
    setBusy(true);
    const r = await exec("text.replaceFonts", { fonts });
    setBusy(false);
    if (r) {
      toast({ tone: "success", title: fonts.length === 1 ? "Font replaced" : `${fonts.length} fonts replaced`, description: "⌘Z undoes it." });
      onDone();
    }
  };
  return (
    <DialogContent
      title="Missing fonts"
      icon={<IconText />}
      width="medium"
      description="These layers use fallback fonts. Install the missing fonts and rescan, or choose replacements."
      footer={
        <>
          <Button variant="ghost" icon={<IconRotate />} disabled={busy} loading={rescan.isPending} onClick={rescanFonts} className="missing-fonts__rescan">
            Rescan fonts
          </Button>
          <Button variant="ghost" onClick={onDone}>
            Cancel
          </Button>
          <Button variant="primary" disabled={busy || rescan.isPending || !fonts.length} onClick={() => void replace()}>
            {missing.length === 1 ? "Replace font" : "Replace selected"}
          </Button>
        </>
      }
    >
      <ul className="missing-fonts" aria-label="Replacements">
        {missing.map((m) => (
          <li key={m.family} className="missing-fonts__row">
            <div className="missing-fonts__from">
              <span className="u-truncate">{m.family}</span>
              <span className="u-muted">{m.layers === 1 ? "1 layer" : `${m.layers} layers`}</span>
            </div>
            <IconArrowRight className="missing-fonts__arrow" aria-hidden />
            <FontPicker value={selected(m.family)} missing={false} side="bottom" label={`Replace ${m.family} with`} onChange={(f) => setChoices((x) => new Map(x).set(m.family, f))} />
          </li>
        ))}
      </ul>
    </DialogContent>
  );
}
