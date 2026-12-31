import type { Node, NodeId } from "@vangogh/engine";
import { IconButton, ScrollArea, Tabs, TabsContent, TabsList, TabsTrigger } from "@vangogh/ui";
import { IconHistory, IconPreferences } from "@vangogh/ui/icons";
import { blendCss, colorToCss, paintColor, paintToCss, visiblePaints } from "../paint/color";
import { effectiveNode } from "../doc/geometry";
import { effectsCss } from "../doc/effects";
import { usePreview } from "../doc/preview";
import { sameItems, useDoc } from "../doc/useFileSync";
import { DesignCheckPanel } from "../checks/DesignCheckPanel";
import { CodeSection } from "../export/CodeSection";
import { LayerHistory } from "../versions/LayerHistory";
import { CommentsPanel } from "../comments/CommentsPanel";
import { ReviewPanel } from "../review/ReviewPanel";
import { VersionsPanel } from "../versions/VersionsPanel";
import { layerToSvg } from "../export";
import { useEditor, type RightTab } from "../store";
import { FramePresets } from "../inspector/FramePresetPicker";
import { isPercent, lengthValue } from "../doc/richText";
import { SessionsSection } from "../ai/SessionsSection";
import { DesignTab } from "../inspector/DesignTab";
import { PanelResize } from "./StudioLayout";
import { useNavigate } from "../../navigation";

function VectorSvg({ id }: { id: NodeId }) {
  const svg = useDoc((s) => (s.doc?.get(id) ? layerToSvg(s.doc, id).svg : ""));
  if (!svg) return null;
  return (
    <>
      <div className="inspect__label">SVG</div>
      <pre className="inspect__code u-mono">{svg}</pre>
    </>
  );
}

function cssFor(n: Node): string {
  const lines = [`/* ${n.name} */`, `width: ${Math.round(n.size.w)}px;`, `height: ${Math.round(n.size.h)}px;`];
  // Vectors hand off as SVG (below); their paints aren't box backgrounds or borders.
  const vector = n.kind === "vector";
  if (n.cornerRadius && !vector) lines.push(`border-radius: ${n.cornerRadius}px;`);
  const fill = vector ? undefined : visiblePaints(n.fills).at(-1);
  if (fill?.type === "gradient" && n.kind === "text") lines.push(`background: ${paintToCss(fill, n.size)};`, "background-clip: text;", "color: transparent;");
  else if (fill) lines.push(`${n.kind === "text" ? "color" : "background"}: ${paintToCss(fill, n.size)};`);
  const stroke = vector ? undefined : visiblePaints(n.strokes).at(-1);
  if (stroke && n.strokeWeight) {
    // CSS borders sit inside (box-sizing: border-box); outside strokes are outlines.
    const style = n.strokeStyle?.dashes.length ? "dashed" : "solid";
    const w = n.strokeStyle?.weights;
    if (w) {
      // Per-side strokes are CSS border widths (outlines can't vary per side).
      lines.push(`border-style: ${style};`, `border-color: ${colorToCss(paintColor(stroke), stroke.opacity)};`, `border-width: ${w.top}px ${w.right}px ${w.bottom}px ${w.left}px;`);
    } else {
      const prop = n.strokeStyle?.align === "outside" ? "outline" : "border";
      lines.push(`${prop}: ${n.strokeWeight}px ${style} ${colorToCss(paintColor(stroke), stroke.opacity)};`);
    }
  }
  if (n.text) {
    lines.push(`font-family: "${n.text.fontFamily}";`, `font-size: ${n.text.fontSize}px;`, `font-weight: ${n.text.fontWeight};`);
    // Percentages of the font size stay relative: line-height 150%, letter-spacing in em (1% = 0.01em).
    const { lineHeight: lh, letterSpacing: ls } = n.text;
    if (lh !== undefined) lines.push(`line-height: ${isPercent(lh) ? `${lh.value}%` : `${lh}px`};`);
    if (lengthValue(ls)) lines.push(`letter-spacing: ${isPercent(ls) ? `${Math.round(ls.value * 100) / 10000}em` : `${ls}px`};`);
    if (n.text.align !== "left") lines.push(`text-align: ${n.text.align};`);
  }
  if (n.opacity !== 1) lines.push(`opacity: ${Math.round(n.opacity * 100) / 100};`);
  const blend = blendCss(n.blendMode);
  if (blend) lines.push(`mix-blend-mode: ${blend};`);
  lines.push(...effectsCss(n));
  return lines.join("\n");
}

export function RightPanel() {
  const commenting = useEditor((s) => s.tool === "comment");
  const reviewing = useEditor((s) => s.reviewPanel);
  const checking = useEditor((s) => s.checkPanel);
  const versions = useEditor((s) => (s.versionsPanel ? s.fileId : null));
  // Figma: while the Frame tool is active the sidebar lists frame presets.
  const framing = useEditor((s) => s.tool === "frame");
  if (versions) return <VersionsPanel fileId={versions} />;
  return commenting ? <CommentsPanel /> : reviewing ? <ReviewPanel /> : checking ? <DesignCheckPanel /> : framing ? <FramePresets /> : <PropertiesPanel />;
}

function PropertiesPanel() {
  const navigate = useNavigate();
  const tab = useEditor((s) => s.rightTab);
  const setTab = useEditor((s) => s.setRightTab);
  const selection = useEditor((s) => s.selection);
  const pageId = useEditor((s) => s.pageId);
  const base = useDoc((s) => selection.map((id) => s.doc?.get(id)).filter((n): n is Node => !!n), sameItems);
  const isScreen = useDoc((s) => selection.length === 1 && !!s.doc?.isScreen(selection[0]!));
  const overrides = usePreview((s) => s.overrides);
  // Show previewed values (drags, scrubbing) so the panel follows the canvas live.
  const nodes = base.map((n) => effectiveNode(n, overrides[n.id]));
  const ids = base.map((n) => n.id);
  const key = ids.join(",") || "none";

  return (
    <aside className="right-panel" aria-label="Properties">
      <Tabs value={tab} onValueChange={(v) => setTab(v as RightTab)} className="right-panel__tabs">
        <div className="inspector-head">
        <TabsList aria-label="Property tabs" variant="page">
          <TabsTrigger value="design">Design</TabsTrigger>
          <TabsTrigger value="inspect">Inspect</TabsTrigger>
          <TabsTrigger value="ai" data-ai=""><span className="pixel-companion" aria-hidden />AI chat</TabsTrigger>
        </TabsList>
        {/* The same head in every mode (E-02 §4): tab positions never move. Close AI chat lives in the session head. */}
        <span className="inspector-head__tools">
          <IconButton icon={<IconPreferences />} label="Appearance settings" onClick={() => void navigate({ to: "/settings/$section", params: { section: "appearance" } })} />
          <IconButton icon={<IconHistory />} label="Version history" onClick={() => useEditor.getState().setVersionsPanel(true)} />
        </span>
        </div>
        <TabsContent value="ai" className="inspector-chat"><SessionsSection /></TabsContent>
        {tab !== "ai" && <ScrollArea className="right-panel__scroll">
          <TabsContent value="design">
            <DesignTab key={key} nodes={nodes} ids={ids} isScreen={isScreen} pageId={pageId} />
          </TabsContent>
          <TabsContent value="inspect">
            {nodes.length ? (
              <div className="inspect">
                {nodes.length === 1 ? <CodeSection id={nodes[0]!.id} /> : <p className="list-note">Select one layer to see it as code.</p>}
                {nodes.slice(0, 5).map((n) => (
                  <div key={n.id}>
                    <div className="inspect__label">{nodes.length > 1 ? `CSS · ${n.name}` : "Layer CSS"}</div>
                    <pre className="inspect__code u-mono">{cssFor(n)}</pre>
                    {n.kind === "vector" ? <VectorSvg id={n.id} /> : null}
                  </div>
                ))}
                {nodes.length === 1 ? <LayerHistory id={nodes[0]!.id} /> : null}
              </div>
            ) : (
              <div className="inspect-idle">
                <h3 className="inspect-idle__title">Code and history</h3>
                <p className="inspect-idle__text">Select a layer on the canvas or in Layers.</p>
              </div>
            )}
          </TabsContent>
        </ScrollArea>}
      </Tabs>
      <PanelResize side="right" />
    </aside>
  );
}
