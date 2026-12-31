import type { NodeId } from "@vangogh/engine";
import { frameLike } from "../doc/kinds";
import type { TextAlign } from "@vangogh/engine";
import { IconButton, NumberInput, Select } from "@vangogh/ui";
import { IconAlignBottom, IconAlignCenterX, IconAlignCenterY, IconAlignLeft, IconAlignRight, IconAlignTop, IconCompanion, IconEditLine, IconOpacity, IconRadius, IconText, IconTextCenter, IconTextLeft, IconTextRight } from "@vangogh/ui/icons";
import { useState, type ReactNode, type RefObject } from "react";
import { askAi } from "../ai/runs";
import { exec, numberBinding, run } from "../doc/actions";
import { alignCommand, type AlignEdge } from "../doc/commands";
import { useDoc } from "../doc/useFileSync";
import { weightOptions } from "../layers/labels";
import { useEditor } from "../store";
import { colorToHex, visiblePaints } from "../paint/color";
import { useScreenRect } from "./useScreenRect";

const SWATCHES = ["#111111", "#FFFFFF", "#1473E6", "#2D9D78", "#F5A623", "#D7373F", "#6B6B6B", "#ECEFF3"];

const TEXT_ALIGN: { value: TextAlign; label: string; icon: ReactNode }[] = [
  { value: "left", label: "Align text left", icon: <IconTextLeft /> },
  { value: "center", label: "Align text center", icon: <IconTextCenter /> },
  { value: "right", label: "Align text right", icon: <IconTextRight /> },
];

/** Placing the element inside its container (node.align with one layer = align to the parent). */
const IN_PARENT: { edge: AlignEdge; label: string; icon: ReactNode }[] = [
  { edge: "left", label: "Align left in container", icon: <IconAlignLeft /> },
  { edge: "horizontalCenter", label: "Center horizontally in container", icon: <IconAlignCenterX /> },
  { edge: "right", label: "Align right in container", icon: <IconAlignRight /> },
  { edge: "top", label: "Align top in container", icon: <IconAlignTop /> },
  { edge: "verticalCenter", label: "Center vertically in container", icon: <IconAlignCenterY /> },
  { edge: "bottom", label: "Align bottom in container", icon: <IconAlignBottom /> },
];


/** Floating mini-inspector for the Visual edits tool. Every change is one ordinary command. */
export function VisualEditsInspector({ id, rootRef }: { id: NodeId; rootRef: RefObject<HTMLElement | null> }) {
  const rect = useScreenRect(id);
  const node = useDoc((s) => s.doc?.get(id));
  // Layers directly on a page (screens, loose shapes) have no container to align in.
  const inContainer = useDoc((s) => {
    const p = node?.parent ? s.doc?.get(node.parent) : undefined;
    return !!p && (frameLike(p) || p.kind === "group");
  });
  const { setEditingText } = useEditor.getState();
  const [prompt, setPrompt] = useState("");
  if (!rect || !node) return null;

  // Leave room for the selection's size label under the element.
  const below = rect.top + rect.height + 30;
  const height = inContainer || node.kind === "text" ? 190 : 150;
  const fitsBelow = below + height < (rootRef.current?.clientHeight ?? 9999);
  const top = fitsBelow ? below : Math.max(8, rect.top - height - 8);
  const left = Math.max(8, Math.min(rect.left, (rootRef.current?.clientWidth ?? 9999) - 328));
  const isText = node.kind === "text" && !!node.text;
  const hasRadius = node.kind === "rectangle" || frameLike(node);
  const fill = visiblePaints(node.fills).at(-1);
  const fillHex = fill?.type === "solid" ? colorToHex(fill.color) : null;
  const ids = [id];

  return (
    <div className="ve" data-overlay role="group" aria-label={`Visual edits: ${node.name}`} style={{ transform: `translate(${left}px, ${top}px)` }} onPointerDown={(e) => e.stopPropagation()}>
      <div className="ve__row">
        <span className="ve__label">{isText ? "Color" : "Fill"}</span>
        <div className="ve__swatches" role="radiogroup" aria-label={isText ? "Text color" : "Fill color"}>
          {SWATCHES.map((c) => (
            <button
              key={c}
              type="button"
              role="radio"
              aria-checked={fillHex === c}
              aria-label={c}
              className="ve__swatch"
              style={{ background: c }}
              onClick={() => fillHex !== c && void exec("node.setFill", { ids, color: c })}
            />
          ))}
        </div>
      </div>
      <div className="ve__row ve__nums" data-text={isText || undefined}>
        {isText ? (
          <>
            <NumberInput
              ariaLabel="Font size"
              label={<IconText />}
              value={node.text!.fontSize}
              min={1}
              max={1000}
              {...numberBinding(ids, (n, v) => ({ text: { ...n.text!, fontSize: v } }), (v) => ({ command: "text.setStyle", args: { ids, fontSize: v } }))}
            />
            <Select
              ariaLabel="Font weight"
              value={String(node.text!.fontWeight)}
              onChange={(v) => void exec("text.setStyle", { ids, fontWeight: Number(v) })}
              options={weightOptions(String(node.text!.fontWeight))}
            />
          </>
        ) : hasRadius ? (
          <NumberInput
            ariaLabel="Corner radius"
            label={<IconRadius />}
            value={node.cornerRadius}
            min={0}
            {...numberBinding(ids, (_n, v) => ({ cornerRadius: v }), (v) => ({ command: "node.setCornerRadius", args: { ids, radius: v } }))}
          />
        ) : null}
        <NumberInput
          ariaLabel="Opacity"
          label={<IconOpacity />}
          value={Math.round(node.opacity * 100)}
          min={0}
          max={100}
          precision={0}
          suffix="%"
          {...numberBinding(ids, (_n, v) => ({ opacity: v / 100 }), (v) => ({ command: "node.setOpacity", args: { ids, opacity: v / 100 } }))}
        />
        {isText ? (
          <button type="button" className="ve__edit" onClick={() => setEditingText(id)} aria-label="Edit text">
            <IconEditLine />
          </button>
        ) : null}
      </div>
      {isText || inContainer ? (
        <div className="ve__row">
          <span className="ve__label">Align</span>
          <div className="ve__align">
            {isText ? (
              <div className="seg" role="radiogroup" aria-label="Text alignment">
                {TEXT_ALIGN.map((a) => (
                  <IconButton
                    key={a.value}
                    label={a.label}
                    icon={a.icon}
                    size="sm"
                    active={node.text!.align === a.value}
                    onClick={() => node.text!.align !== a.value && void exec("text.setStyle", { ids, align: a.value })}
                  />
                ))}
              </div>
            ) : null}
            {inContainer
              ? IN_PARENT.filter((b) => !isText || b.edge === "horizontalCenter" || b.edge === "verticalCenter").map((b) => (
                  <IconButton key={b.edge} label={b.label} icon={b.icon} size="sm" onClick={(e) => void run(alignCommand(ids, b.edge, e.shiftKey))} />
                ))
              : null}
          </div>
        </div>
      ) : null}
      <form
        className="ve__ai"
        onSubmit={(e) => {
          e.preventDefault();
          if (!prompt.trim()) return;
          void askAi({ prompt, scope: [id] }).then((runId) => runId && setPrompt(""));
        }}
      >
        <IconCompanion />
        <input value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Describe the change…" aria-label="Describe the change for AI" />
      </form>
    </div>
  );
}
