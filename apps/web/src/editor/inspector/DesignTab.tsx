import type { Color, Node, NodeId } from "@vangogh/engine";
import { frameLike } from "../doc/kinds";
import { IconButton, Menu, MenuContent, MenuItem, MenuTrigger, NumberInput, Section, Select } from "@vangogh/ui";
import { IconAlignBottom, IconAlignCenterX, IconAlignCenterY, IconAlignLeft, IconAlignRight, IconAlignTop, IconDistributeX, IconDistributeY, IconGrid, IconMore, IconOpacity, IconRadius, IconReset } from "@vangogh/ui/icons";
import { type ReactNode } from "react";
import { plural } from "../../lib/text";
import { DEVICE_LABEL, DEVICE_PRESETS, SCREEN_DEVICES, displayDevice, type DeviceType } from "./devices";
import { distributeSelection, numberBinding, run, setDevice, tidySelection } from "../doc/actions";
import { alignCommand, positionCommand, sizeCommand, type AlignEdge } from "../doc/commands";
import { rotatedTransform, rotationDegrees } from "../doc/geometry";
import { docSnapshot } from "../doc/useFileSync";
import { KIND_LABEL } from "../layers/labels";
import { layerIcon } from "../layers/layerIcons";
import { EffectsSection } from "../paint/EffectsSection";
import { SelectionColorsSection } from "../paint/SelectionColorsSection";
import { TypographySection } from "../text/TypographySection";
import { ScaleSection } from "./ScaleSection";
import { LayoutSection } from "./LayoutSection";
import { ConstraintsControls } from "./ConstraintsSection";
import { StrokeSettings } from "./StrokeSettings";
import { PaintsSection } from "../paint/PaintRows";
import { CHORDS } from "../../lib/shortcuts";
import { CornerSmoothing, EndPointsSection, PointsSection } from "./ShapeSettings";
import { LayoutGridSection } from "./LayoutGridSection";
import { BindingAnchor, useBinding } from "../designSystem/binding";
import { ModeMenu, ModeRows } from "../designSystem/ModePicker";
import { PageInspector } from "./PageInspector";
import { ComponentSection, ComponentTitleAction } from "../designSystem/ComponentSection";
import { ExportSection } from "./ExportSection";
import { BooleanSection, MaskSection, PolygonSection, AbsoluteToggle, BlendMenu } from "./ShapeSections";

const BLACK: Color = { r: 0, g: 0, b: 0, a: 1 };
const DEFAULT_FILL: Color = { r: 0xd9 / 255, g: 0xd9 / 255, b: 0xd9 / 255, a: 1 };

import { common, asNumber } from "./values";

/* ---------- Sections ---------- */

const ALIGN_BUTTONS: { edge: AlignEdge; label: string; icon: ReactNode; key: string }[] = [
  { edge: "left", label: "Align left", icon: <IconAlignLeft />, key: "Alt+A" },
  { edge: "horizontalCenter", label: "Align horizontal centers", icon: <IconAlignCenterX />, key: "Alt+H" },
  { edge: "right", label: "Align right", icon: <IconAlignRight />, key: "Alt+D" },
  { edge: "top", label: "Align top", icon: <IconAlignTop />, key: "Alt+W" },
  { edge: "verticalCenter", label: "Align vertical centers", icon: <IconAlignCenterY />, key: "Alt+V" },
  { edge: "bottom", label: "Align bottom", icon: <IconAlignBottom />, key: "Alt+S" },
];

/** A screen's device and preset: one select fits the identity row; device and preset take a row of their own. */
function screenPresets(node: Node) {
  const device = displayDevice(node);
  return { device, presets: device === "custom" ? [] : DEVICE_PRESETS.filter((p) => p.device === device) };
}

function DeviceSelect({ node, className }: { node: Node; className?: string }) {
  const { device } = screenPresets(node);
  return (
    <Select<DeviceType>
      ariaLabel="Device"
      className={className}
      value={device}
      onChange={(d) => d !== device && setDevice(node.id, d)}
      options={[...SCREEN_DEVICES, "custom" as const].map((d) => ({ value: d, label: DEVICE_LABEL[d] }))}
    />
  );
}

function ScreenSection({ node }: { node: Node }) {
  const { device, presets } = screenPresets(node);
  return (
    <div className="grid2">
      <DeviceSelect node={node} />
      <Select
        ariaLabel="Device preset"
        value={node.screen?.presetId ?? presets[0]!.id}
        onChange={(p) => setDevice(node.id, device, p)}
        options={presets.map((p) => ({ value: p.id, label: p.name, hint: `${p.w} × ${p.h}` }))}
      />
    </div>
  );
}

export function DesignTab({ nodes, ids, isScreen, pageId }: { nodes: Node[]; ids: NodeId[]; isScreen: boolean; pageId: NodeId | null }) {
  if (!nodes.length) return <PageInspector pageId={pageId} />;
  const single = nodes.length === 1 ? nodes[0]! : null;
  const title = single ? (isScreen ? single.name || "Screen" : KIND_LABEL[single.kind]) : plural(nodes.length, "layer");
  const texts = nodes.filter((n) => n.kind === "text" && n.text);
  const allText = texts.length === nodes.length;
  const radiusNodes = nodes.every((n) => n.kind === "rectangle" || frameLike(n));
  const canAlign = nodes.length > 1 || (single !== null && !isScreen);

  const strokeWeight = common(nodes, (n) => n.strokeWeight);
  const opacityBinding = useBinding(nodes, "opacity");
  // Layers inside an instance sit where its main puts them (Figma: no position edits there).
  const held = nodes.some((n) => !!n.instanceSource);
  const radiusBinding = useBinding(nodes, "cornerRadius");
  const fillLabel = allText ? "Text color" : "Fill";
  const allLines = nodes.every((n) => n.kind === "line");
  // Sections are canvas regions (fill and stroke only); slices are bare export areas (Figma).
  const slices = nodes.some((n) => n.kind === "slice");
  const regions = slices || nodes.some((n) => n.kind === "section");

  return (
    <div className="insp">
      {/* The kind, as Figma's panel header; a screen adds its device here. */}
      {/* A main, set or instance is titled by its own section below. */}
      {single && (single.kind === "component" || single.kind === "componentSet" || single.kind === "instance") ? null : (
        <Section
          title={title}
          actions={
            <>
              {/* C-01 761:1: the object's own icon leads the identity row (placed first by CSS order). */}
              {single ? <span className="insp-identity__icon" aria-hidden="true">{layerIcon(single, isScreen)}</span> : null}
              {/* Q-03 717:1: one 56 px identity row where the device select fits beside the name. */}
              {single && isScreen && !screenPresets(single).presets.length ? <DeviceSelect node={single} className="insp-identity__select" /> : null}
              <ComponentTitleAction nodes={nodes} />
            </>
          }
        >
          {single && isScreen && screenPresets(single).presets.length ? <ScreenSection node={single} /> : null}
        </Section>
      )}
      {/* UI3: the component section comes first, above Position (Figma § 2). */}
      <ComponentSection nodes={nodes} />

      <Section title="Position and rotation" actions={<AbsoluteToggle nodes={nodes} ids={ids} />}>
        <div className={allLines ? "grid2" : "position-fields"}>
          <NumberInput
            ariaLabel="X"
            disabled={held}
            label="X"
            value={asNumber(common(nodes, (n) => n.transform.e))}
            {...numberBinding(ids, (n, v) => ({ transform: { ...n.transform, e: v } }), (v) => positionCommand(ids, "x", v), { read: (n) => n.transform.e, command: (some, v) => positionCommand(some, "x", v) })}
          />
          <NumberInput
            ariaLabel="Y"
            disabled={held}
            label="Y"
            value={asNumber(common(nodes, (n) => n.transform.f))}
            {...numberBinding(ids, (n, v) => ({ transform: { ...n.transform, f: v } }), (v) => positionCommand(ids, "y", v), { read: (n) => n.transform.f, command: (some, v) => positionCommand(some, "y", v) })}
          />
          {/* W/H live in Layout (with their resizing); a line's length stays here. */}
          {allLines ? (
            <NumberInput
              ariaLabel="Length"
              label="L"
              min={1}
              value={asNumber(common(nodes, (n) => n.size.w))}
              {...numberBinding(ids, (n, v) => ({ size: { ...n.size, w: v } }), (v) => sizeCommand(ids, "w", v))}
            />
          ) : null}
          <NumberInput
            ariaLabel="Rotation"
            disabled={held}
            label={<IconReset />}
            suffix="°"
            precision={2}
            value={asNumber(common(nodes, (n) => Math.round(rotationDegrees(n.transform) * 100) / 100))}
            {...numberBinding(
              ids,
              (n, v) => {
                const doc = docSnapshot().doc;
                return doc ? { transform: rotatedTransform(doc, n.id, v - rotationDegrees(doc.get(n.id)!.transform)) } : {};
              },
              (v) => ({ command: "node.setRotation", args: { ids, degrees: v } }),
              { read: (n) => Math.round(rotationDegrees(n.transform) * 100) / 100, command: (some, v) => ({ command: "node.setRotation", args: { ids: some, degrees: v } }) },
            )}
          />
        </div>
        <div className="align-row" role="group" aria-label="Align">
          {ALIGN_BUTTONS.map((b) => (
            <IconButton key={b.edge} label={b.label} shortcut={b.key} icon={b.icon} size="sm" disabled={!canAlign} onClick={(e) => void run(alignCommand(ids, b.edge, e.shiftKey))} />
          ))}
          <Menu>
            <MenuTrigger asChild>
              <IconButton label="Distribute and tidy up" icon={<IconMore />} size="sm" disabled={nodes.length < 2} />
            </MenuTrigger>
            <MenuContent align="end">
              <MenuItem icon={<IconDistributeX />} shortcut={CHORDS.distributeH} disabled={nodes.length < 3} onSelect={() => distributeSelection("horizontal")}>
                Distribute horizontal spacing
              </MenuItem>
              <MenuItem icon={<IconDistributeY />} shortcut={CHORDS.distributeV} disabled={nodes.length < 3} onSelect={() => distributeSelection("vertical")}>
                Distribute vertical spacing
              </MenuItem>
              <MenuItem icon={<IconGrid />} shortcut="Ctrl+Alt+T" onSelect={tidySelection}>
                Tidy up
              </MenuItem>
            </MenuContent>
          </Menu>
        </div>
        <ConstraintsControls nodes={nodes} ids={ids} />
      </Section>

      {regions ? null : <LayoutSection nodes={nodes} ids={ids} />}

      {regions ? null : (
      <Section
        title="Appearance"
        actions={
          <>
            <ModeMenu nodes={nodes} />
            <BlendMenu ids={ids} />
          </>
        }
      >
        <ModeRows nodes={nodes} />
        <div className="grid2 appearance-fields">
          <BindingAnchor binding={opacityBinding}>
          <NumberInput
            {...opacityBinding.fieldProps}
            ariaLabel="Opacity"
            label={<IconOpacity />}
            value={asNumber(common(nodes, (n) => Math.round(n.opacity * 100)))}
            min={0}
            max={100}
            precision={0}
            suffix="%"
            {...numberBinding(ids, (_n, v) => ({ opacity: v / 100 }), (v) => ({ command: "node.setOpacity", args: { ids, opacity: v / 100 } }), {
              read: (n) => Math.round(n.opacity * 100),
              command: (some, v) => ({ command: "node.setOpacity", args: { ids: some, opacity: v / 100 } }),
            })}
          />
          </BindingAnchor>
          {radiusNodes ? (
            <div className="radius-field">
            <BindingAnchor binding={radiusBinding}>
            <NumberInput
              {...radiusBinding.fieldProps}
              ariaLabel="Corner radius"
              label={<IconRadius />}
              value={asNumber(common(nodes, (n) => n.cornerRadius))}
              min={0}
              {...numberBinding(ids, (_n, v) => ({ cornerRadius: v }), (v) => ({ command: "node.setCornerRadius", args: { ids, radius: v } }), {
                read: (n) => n.cornerRadius,
                command: (some, v) => ({ command: "node.setCornerRadius", args: { ids: some, radius: v } }),
              })}
            />
            </BindingAnchor>
            <CornerSmoothing nodes={nodes} ids={ids} />
            </div>
          ) : null}
        </div>
      </Section>
      )}
      <PointsSection />

      {allText ? <TypographySection nodes={texts} ids={ids} /> : null}
      <EndPointsSection nodes={nodes} ids={ids} />
      {nodes.every((n) => n.kind === "polygon" || n.kind === "star") ? <PolygonSection nodes={nodes} ids={ids} /> : null}
      <BooleanSection nodes={nodes} ids={ids} />
      <MaskSection nodes={nodes} ids={ids} />
      <ScaleSection ids={ids} />

      {allLines || slices ? null : <PaintsSection title={fillLabel} list="fills" nodes={nodes} ids={ids} addColor={allText ? BLACK : DEFAULT_FILL} />}

      {slices ? null : (
        <PaintsSection title="Stroke" list="strokes" nodes={nodes} ids={ids} addColor={BLACK}>
          {nodes.every((n) => n.strokes.length) ? <StrokeSettings nodes={nodes} ids={ids} weight={asNumber(strokeWeight)} /> : null}
        </PaintsSection>
      )}
      {slices ? null : <SelectionColorsSection nodes={nodes} ids={ids} />}
      {regions ? null : <EffectsSection nodes={nodes} ids={ids} />}
      <LayoutGridSection nodes={nodes} ids={ids} />
      <ExportSection ids={ids} nodes={nodes} />
    </div>
  );
}

/** A vector's SVG, as export draws it (dev handoff of icons and illustrations). */
