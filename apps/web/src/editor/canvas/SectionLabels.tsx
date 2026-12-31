import type { NodeId } from "@vangogh/engine";
import { useMemo, useState, type CSSProperties } from "react";
import { RenameField } from "../../components/RenameField";
import { renameNode } from "../doc/actions";
import { usePreview } from "../doc/preview";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { sectionPillColors, sectionPillPlacement } from "./sectionPill";

/*
 * Section titles (P4.5c, UF2.32; Figma): each section's name in a pill of its own colour — above a
 * section on the page, inside the top-left corner of a nested one. A click on the pill selects the
 * section; a double-click renames it.
 */
export function SectionLabels({ pageId }: { pageId: NodeId }) {
  const doc = useDoc((s) => s.doc);
  const version = useDoc((s) => s.version);
  const viewport = useEditor((s) => s.viewport);
  const selection = useEditor((s) => s.selection);
  const ov = usePreview((s) => s.overrides);
  const [renaming, setRenaming] = useState<NodeId | null>(null);
  const sections = useMemo(
    () => (doc ? doc.subtree(pageId).filter((id) => doc.get(id)?.kind === "section" && doc.get(id)!.visible) : []),
    [doc, pageId, version],
  );
  if (!doc || !sections.length) return null;
  return (
    <div className="cv-section-labels">
      {sections.map((id) => {
        const n = doc.get(id);
        const at = n ? sectionPillPlacement(doc, id, viewport, ov) : null;
        if (!n || !at) return null;
        const colors = sectionPillColors(n.fills);
        const style = {
          transform: `translate(${at.x}px, ${at.y}px)`,
          maxWidth: at.maxWidth,
          ...(colors ? { "--pill-bg": colors.background, "--pill-border": colors.border, "--pill-text": colors.text } : {}),
        } as CSSProperties;
        if (renaming === id) {
          return (
            <div key={id} className="cv-section-label cv-section-label--rename" data-overlay style={{ ...style, maxWidth: undefined, minWidth: Math.min(at.maxWidth, 160) }}>
              <RenameField
                value={n.name}
                ariaLabel="Section name"
                onCommit={(name) => {
                  renameNode(id, name);
                  setRenaming(null);
                }}
                onCancel={() => setRenaming(null)}
              />
            </div>
          );
        }
        return (
          <button
            key={id}
            type="button"
            className="cv-section-label"
            data-section-label={id}
            data-outside={at.outside || undefined}
            data-overlay
            data-selected={selection.includes(id) || undefined}
            style={style}
            title="Click to select · double-click to rename"
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.stopPropagation();
              useEditor.getState().select([id]);
            }}
            onDoubleClick={() => setRenaming(id)}
          >
            {n.name}
          </button>
        );
      })}
    </div>
  );
}
