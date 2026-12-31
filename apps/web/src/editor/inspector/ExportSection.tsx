import type { Node, NodeId } from "@vangogh/engine";
import { Button, IconButton, Input, Section, Select, toast, useCommitField } from "@vangogh/ui";
import { IconDownload, IconMinus, IconPlus } from "@vangogh/ui/icons";
import { useEffect, useState } from "react";
import { plural } from "../../lib/text";
import { run } from "../doc/actions";
import { docSnapshot } from "../doc/useFileSync";
import { DEFAULT_EXPORT, exportAndDownload, type ExportFormat, type ExportSetting } from "../export";

const SCALES = [0.5, 0.75, 1, 1.5, 2, 3, 4];
const NO_SETTINGS: readonly ExportSetting[] = [];

/** The suffix field of an export row: edits locally, saves on Enter or blur (one undo step), Esc reverts. */
function SuffixField({ value, onCommit }: { value: string; onCommit: (v: string) => void }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    const v = draft.replace(/[\\/]/g, "").slice(0, 64);
    if (v !== value) onCommit(v);
    else setDraft(value);
  };
  const field = useCommitField({ commit, cancel: () => setDraft(value) });
  return (
    <Input
      aria-label="Suffix"
      placeholder="Suffix"
      value={draft}
      spellCheck={false}
      wrapperClassName="export__suffix"
      onChange={(e) => setDraft(e.target.value)}
      {...field}
    />
  );
}

/**
 * Figma's Export section: one row per scale × suffix × format (saved on the layer with
 * `node.setExports`, so they persist and undo), then one button that exports them all.
 */
export function ExportSection({ ids, nodes }: { ids: NodeId[]; nodes: Node[] }) {
  const [busy, setBusy] = useState(false);
  const lists = nodes.map((n) => n.exports ?? NO_SETTINGS);
  const mixed = lists.some((l) => JSON.stringify(l) !== JSON.stringify(lists[0]));
  const settings = mixed ? NO_SETTINGS : (lists[0] ?? NO_SETTINGS);
  const update = (next: ExportSetting[]) => void run({ command: "node.setExports", args: { ids, exports: next } });
  const withSettings = nodes.filter((n) => n.exports?.length);
  const label = nodes.length === 1 ? `Export ${nodes[0]!.name}` : `Export ${plural(withSettings.length, "layer")}`;
  const doExport = async () => {
    const doc = docSnapshot().doc;
    if (!doc || busy) return;
    setBusy(true);
    try {
      const count = await exportAndDownload(doc, withSettings.map((n) => ({ id: n.id, settings: n.exports! })));
      toast({ tone: "success", title: `Exported ${plural(count, "file")}` });
    } catch (err) {
      toast({ tone: "danger", title: "Export failed", description: err instanceof Error ? err.message : String(err) });
    } finally {
      setBusy(false);
    }
  };
  const add = () => update(mixed ? [DEFAULT_EXPORT] : [...settings, settings.length ? { ...settings.at(-1)!, scale: Math.min(4, settings.at(-1)!.scale + 1) } : DEFAULT_EXPORT]);
  return (
    <Section title="Export" actions={<IconButton label="Add export setting" icon={<IconPlus />} size="sm" onClick={add} />}>
      {mixed ? (
        <div className="export">
          <p className="export__mixed">Mixed export settings. Click + to replace them on all {plural(nodes.length, "layer")}.</p>
          <Button variant="primary" className="export__btn" icon={<IconDownload />} loading={busy} onClick={() => void doExport()}>
            {label}
          </Button>
        </div>
      ) : settings.length ? (
        <div className="export">
          {settings.map((s, i) => (
            <div key={i} className="export__row">
              <Select
                ariaLabel="Scale"
                value={String(s.scale)}
                onChange={(v) => update(settings.map((x, j) => (j === i ? { ...x, scale: Number(v) } : x)))}
                options={(SCALES.includes(s.scale) ? SCALES : [...SCALES, s.scale].sort((a, b) => a - b)).map((v) => ({ value: String(v), label: `${v}x`, disabled: (s.format === "svg" || s.format === "pdf") && v !== 1 }))}
              />
              <SuffixField value={s.suffix} onCommit={(suffix) => update(settings.map((x, j) => (j === i ? { ...x, suffix } : x)))} />
              <Select<ExportFormat>
                ariaLabel="Format"
                value={s.format}
                onChange={(v) => update(settings.map((x, j) => (j === i ? { ...x, format: v, scale: v === "svg" || v === "pdf" ? 1 : x.scale } : x)))}
                options={[
                  { value: "png", label: "PNG" },
                  { value: "jpg", label: "JPG" },
                  { value: "svg", label: "SVG" },
                  { value: "pdf", label: "PDF" },
                ]}
              />
              <IconButton label="Remove export setting" icon={<IconMinus />} size="sm" onClick={() => update(settings.filter((_, j) => j !== i))} />
            </div>
          ))}
          <Button variant="primary" className="export__btn" icon={<IconDownload />} loading={busy} onClick={() => void doExport()}>
            {label}
          </Button>
        </div>
      ) : null}
    </Section>
  );
}

/** Boolean groups: switch the operation; or combine 2+ selected shapes into one (Figma's boolean menu). */
