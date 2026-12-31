import { ROOT_ID, type NodeId } from "@vangogh/engine";
import { IconButton, Section } from "@vangogh/ui";
import { IconArrowUpRight, IconChevronRight, IconDownload, IconReset, IconText, IconVariable } from "@vangogh/ui/icons";
import { fontKey } from "../../api/fonts";
import { useFonts } from "../../api/queries";
import { BUNDLED_FONT_FAMILY } from "../doc/richText";
import { FontPicker } from "../text/TypographySection";
import { plural } from "../../lib/text";
import { previewNodes, run } from "../doc/actions";
import { useDoc } from "../doc/useFileSync";
import { useExportDialog } from "../export/ExportDialog";
import { paintColor } from "../paint/color";
import { PaintRow } from "../paint/PaintRows";
import { ModeMenu, ModeRows } from "../designSystem/ModePicker";
import { LocalStylesSection } from "../designSystem/LocalStylesSection";
import { collections, variablesOf } from "../designSystem/variables";
import { useVariablesView } from "../designSystem/viewState";
import { themeCanvasColor } from "../canvas/pageBackground";
import { useApp } from "../../state/app";

/*
 * The Design tab with nothing selected (Atelier E-01b, 544:1): the page's canvas colour, then the
 * file's resources as short action rows — Local variables opens the variables view, Local styles
 * creates (and lists what exists), Export opens the export flow. No empty-state copy.
 */

function LocalVariablesRow() {
  const count = useDoc((s) => (s.doc ? collections(s.doc).reduce((n, c) => n + variablesOf(s.doc!, c.id).length, 0) : 0));
  return (
    <button type="button" className="resource-row" onClick={() => useVariablesView.getState().show()}>
      <IconVariable />
      <span className="resource-row__label">Local variables</span>
      {count ? <span className="resource-row__meta">{plural(count, "variable")}</span> : null}
      <IconArrowUpRight className="resource-row__end" aria-hidden />
    </button>
  );
}

function DocumentFont() {
  const family = useDoc((s) => s.doc?.get(ROOT_ID)?.document?.defaultFontFamily);
  const fonts = useFonts();
  const missing = !!family && fonts.isSuccess && !fonts.data.families.some((f) => fontKey(f.family) === fontKey(family));
  const setFont = (value: string | null) => void run({ command: "document.setDefaultFont", args: { family: value } });
  return (
    <div className="resource-row document-font">
      <IconText />
      <span>Default font</span>
      <FontPicker label="Font for new text in this file" value={family ?? BUNDLED_FONT_FAMILY} missing={missing} onChange={setFont} preload={false} />
      {family ? <IconButton label="Reset default font" icon={<IconReset />} size="sm" onClick={() => setFont(null)} /> : null}
    </div>
  );
}

export function PageInspector({ pageId }: { pageId: NodeId | null }) {
  const page = useDoc((s) => (pageId ? s.doc?.get(pageId) : undefined));
  const own = page?.page?.background;
  useApp((s) => s.theme); // a page without a colour of its own shows the theme's canvas
  const bg = own ?? themeCanvasColor();
  return (
    <div className="page-inspector">
      <Section title="Page" actions={page ? <ModeMenu nodes={[page]} page /> : null}>
        {page ? <ModeRows nodes={[page]} /> : null}
        {page && bg ? (
          <div className="page-canvas">
            <span className="page-canvas__label">Canvas</span>
            <PaintRow
              label="Canvas"
              paint={{ type: "solid", color: bg, opacity: 1, visible: true }}
              opaque
              solidOnly
              trailing={own ? (
                <IconButton
                  label="Use the theme's canvas"
                  icon={<IconReset />}
                  size="sm"
                  onClick={() => void run({ command: "node.setProperties", args: { ids: [page.id], properties: { "page.background": null } } }, { clear: [page.id] })}
                />
              ) : false}
              onChange={(p, final) => {
                const background = { ...paintColor(p), a: 1 };
                if (final) void run({ command: "node.setProperties", args: { ids: [page.id], properties: { "page.background": background } } }, { clear: [page.id] });
                else previewNodes([page.id], (n) => ({ page: { ...n.page!, background } }));
              }}
            />
          </div>
        ) : null}
      </Section>
      {/* One continuous resource stack under a single page boundary (E-02 §4). */}
      <div className="inspector-resources">
        <LocalVariablesRow />
        <LocalStylesSection />
        <DocumentFont />
        <button type="button" className="resource-row" onClick={() => useExportDialog.getState().show()}>
          <IconDownload aria-hidden />
          <span className="resource-row__label">Export…</span>
          <IconChevronRight className="resource-row__end" aria-hidden />
        </button>
      </div>
    </div>
  );
}
