import { overlayMetrics } from "@vangogh/ui";
import { Bindable } from "../designSystem/binding";
import { frameLike } from "../doc/kinds";
import type { AutoLayout, Node, NodeId, Padding, Sizing } from "@vangogh/engine";
import {
  IconButton,
  Menu,
  MenuContent,
  MenuItem,
  MenuRadioGroup,
  MenuRadioItem,
  MenuSeparator,
  MenuTrigger,
  NumberInput,
  Popover,
  PopoverClose,
  PopoverContent,
  PopoverTrigger,
  Section,
  Select,
  type NumberValue,
} from "@vangogh/ui";
import { IconAdjust, IconChevronDown, IconClose, IconColumn, IconGapX, IconGapY, IconGrid, IconHeight, IconMinus, IconPaddingSides, IconPaddingX, IconPaddingY, IconPlus, IconRow, IconWidth, IconWrap } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import { numberBinding, run } from "../doc/actions";
import { sizeCommand } from "../doc/commands";
import { alignCell, alignFromCell, effectiveSizing, flowParent, hasAutoLayout, same, sizingOptions } from "../doc/layout";
import { docSnapshot, sameItems, useDoc } from "../doc/useFileSync";
import { useTextSession } from "../canvas/textSession";
import { GridCellFields, GridFields } from "./GridFields";

/*
 * Design ▸ Layout (Figma UI3's Layout section; TODO P4.1, P4.4): auto layout (direction, wrap,
 * grid, alignment, gap incl. Auto, padding, strokes in layout, canvas stacking), each layer's
 * W/H with its resizing (Fixed / Hug / Fill) and min/max, and Clip content for frames. Every
 * change is one registered command: autoLayout.add/remove/set, node.setLayout, node.resize,
 * node.setProperties {clipsContent}.
 */

const num = (v: number | "mixed", digits = 2): NumberValue => (v === "mixed" ? "mixed" : Math.round(v * 10 ** digits) / 10 ** digits);

type Direction = "vertical" | "horizontal" | "wrap" | "grid";
type AutoFrame = Node & { autoLayout: AutoLayout };

const DIRECTIONS: { value: Direction; label: string; icon: ReactNode }[] = [
  { value: "vertical", label: "Vertical layout", icon: <IconColumn /> },
  { value: "horizontal", label: "Horizontal layout", icon: <IconRow /> },
  { value: "wrap", label: "Wrap", icon: <IconWrap /> },
  { value: "grid", label: "Grid", icon: <IconGrid /> },
];

const direction = (al: AutoLayout): Direction => (al.mode !== "grid" && al.wrap ? "wrap" : al.mode);

const SIZING_SHORT: Record<Sizing, string> = { fixed: "Fixed", hug: "Hug", fill: "Fill" };

function setAutoLayout(ids: readonly NodeId[], settings: Record<string, unknown>) {
  void run({ command: "autoLayout.set", args: { ids: [...ids], ...settings } });
}

/* ---------- W / H with resizing ---------- */

function SizeField({ nodes, ids, axis }: { nodes: Node[]; ids: NodeId[]; axis: "h" | "v" }) {
  const key = axis === "h" ? "w" : "h";
  // While its text is being typed, a text layer's W/H follow what's drawn (Figma), not the stored size.
  const live = useTextSession((s) => (s.session?.id && ids.length === 1 && s.session.id === ids[0] ? (s.session.liveSize ?? null) : null));
  const size = live ? live[key] : same(nodes, (n) => n.size[key]);
  const sizing = same(nodes, (n) => effectiveSizing(n)[axis]);
  const doc = docSnapshot().doc;
  // Options valid for every selected layer.
  const options = doc ? sizingOptions(doc, nodes[0]!, axis).map((o) => ({ ...o, disabled: nodes.map((n) => sizingOptions(doc, n, axis).find((x) => x.value === o.value)!.disabled).find(Boolean) })) : [];
  const minKey = axis === "h" ? "minW" : "minH";
  const maxKey = axis === "h" ? "maxW" : "maxH";
  const word = axis === "h" ? "width" : "height";
  const hasMin = nodes.some((n) => n.layout?.[minKey] !== undefined);
  const hasMax = nodes.some((n) => n.layout?.[maxKey] !== undefined);
  const setLayout = (args: Record<string, unknown>) => void run({ command: "node.setLayout", args: { ids: [...ids], ...args } });
  const current = (k: "w" | "h") => (size === "mixed" ? nodes[0]!.size[k] : size);
  return (
    <div className="size-field" data-sizing={sizing === "mixed" ? undefined : sizing}>
      <Bindable nodes={nodes} path={`size.${key}`}>
      <NumberInput
        ariaLabel={axis === "h" ? "Width" : "Height"}
        // Inside an instance only text resizes (docs/08 rule 4); other layers keep the main's size.
        disabled={nodes.some((n) => !!n.instanceSource && n.kind !== "text")}
        label={axis === "h" ? "W" : "H"}
        min={1}
        value={num(size)}
        {...numberBinding(ids, (n, v) => ({ size: { ...n.size, [key]: v } }), (v) => sizeCommand(ids, key, v), {
          read: (n) => n.size[key],
          command: (some, v) => sizeCommand(some, key, v),
        })}
      />
      </Bindable>
      <Menu>
        <MenuTrigger asChild>
          <button type="button" className="size-field__menu" aria-label={`${axis === "h" ? "Horizontal" : "Vertical"} resizing: ${sizing === "mixed" ? "Mixed" : SIZING_SHORT[sizing]}`} title={`${axis === "h" ? "Horizontal" : "Vertical"} resizing`}>
            {sizing === "fixed" ? null : <span>{sizing === "mixed" ? "Mixed" : SIZING_SHORT[sizing]}</span>}
            <IconChevronDown />
          </button>
        </MenuTrigger>
        <MenuContent align="end" className="size-menu">
          <MenuRadioGroup value={sizing === "mixed" ? "" : sizing} onValueChange={(v) => setLayout({ [axis === "h" ? "sizingH" : "sizingV"]: v })}>
            {options.map((o) => (
              <MenuRadioItem key={o.value} value={o.value} disabled={!!o.disabled} hint={o.value === "fixed" ? String(Math.round(current(key))) : undefined} title={o.disabled}>
                {o.label}
              </MenuRadioItem>
            ))}
          </MenuRadioGroup>
          <MenuSeparator />
          {hasMin ? (
            <MenuItem icon={<IconMinus />} onSelect={() => setLayout({ [minKey]: null })}>Remove min {word}</MenuItem>
          ) : (
            <MenuItem icon={<IconPlus />} onSelect={() => setLayout({ [minKey]: Math.round(current(key)) })}>Add min {word}</MenuItem>
          )}
          {hasMax ? (
            <MenuItem icon={<IconMinus />} onSelect={() => setLayout({ [maxKey]: null })}>Remove max {word}</MenuItem>
          ) : (
            <MenuItem icon={<IconPlus />} onSelect={() => setLayout({ [maxKey]: Math.round(current(key)) })}>Add max {word}</MenuItem>
          )}
        </MenuContent>
      </Menu>
    </div>
  );
}

function MinMaxRow({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const fields = (["minW", "maxW", "minH", "maxH"] as const).filter((k) => nodes.some((n) => n.layout?.[k] !== undefined));
  if (!fields.length) return null;
  const LABEL = { minW: "Min W", maxW: "Max W", minH: "Min H", maxH: "Max H" } as const;
  const ARIA = { minW: "Min width", maxW: "Max width", minH: "Min height", maxH: "Max height" } as const;
  return (
    <div className="grid2 minmax">
      {fields.map((k) => (
        <div key={k} className="minmax__field">
          <NumberInput
            ariaLabel={ARIA[k]}
            label={LABEL[k]}
            min={0}
            value={num(same(nodes, (n) => n.layout?.[k] ?? 0))}
            onChange={(v) => void run({ command: "node.setLayout", args: { ids: [...ids], [k]: v } })}
          />
          <IconButton label={`Remove ${ARIA[k].toLowerCase()}`} icon={<IconClose />} size="sm" onClick={() => void run({ command: "node.setLayout", args: { ids: [...ids], [k]: null } })} />
        </div>
      ))}
    </div>
  );
}

/* ---------- Auto layout ---------- */

function AlignGrid({ al, ids }: { al: AutoLayout; ids: NodeId[] }) {
  const cell = alignCell(al);
  const between = al.mode !== "grid" && al.mainAlign === "spaceBetween";
  const vertical = al.mode === "vertical";
  const names = ["top", "center", "bottom"];
  const cols = ["left", "center", "right"];
  return (
    <div className="al-grid" role="radiogroup" aria-label="Alignment" data-dir={al.mode} data-between={between || undefined}>
      {[0, 1, 2].map((row) =>
        [0, 1, 2].map((col) => {
          const active = between ? (vertical ? col === cell.col : row === cell.row) : col === cell.col && row === cell.row;
          const name = row === 1 && col === 1 ? "center" : `${names[row]} ${cols[col]}`;
          return (
            <button
              key={`${row}${col}`}
              type="button"
              role="radio"
              aria-checked={active}
              aria-label={`Align ${name}`}
              title={`Align ${name}`}
              className="al-grid__cell"
              data-active={active || undefined}
              onClick={() => setAutoLayout(ids, alignFromCell(al, col, row))}
            >
              <span className="al-grid__mark" />
            </button>
          );
        }),
      )}
    </div>
  );
}

function PaddingFields({ al, ids, mixed, nodes }: { al: AutoLayout; ids: NodeId[]; mixed: boolean; nodes: readonly Node[] }) {
  const p = al.padding;
  const symmetric = p.left === p.right && p.top === p.bottom;
  const [sides, setSides] = useState(!symmetric);
  const set = (patch: Partial<Padding>) => {
    for (const [k, v] of Object.entries(patch)) setAutoLayout(ids, { [`padding${k[0]!.toUpperCase()}${k.slice(1)}`]: v });
  };
  const pad = (v: number): NumberValue => (mixed ? "mixed" : v);
  if (sides) {
    return (
      <div className="al-pad al-pad--sides">
        <div className="grid4">
          <Bindable nodes={nodes} path="autoLayout.padding.top">
            <NumberInput ariaLabel="Top padding" label="T" min={0} value={pad(p.top)} onChange={(v) => set({ top: v })} />
          </Bindable>
          <Bindable nodes={nodes} path="autoLayout.padding.right">
            <NumberInput ariaLabel="Right padding" label="R" min={0} value={pad(p.right)} onChange={(v) => set({ right: v })} />
          </Bindable>
          <Bindable nodes={nodes} path="autoLayout.padding.bottom">
            <NumberInput ariaLabel="Bottom padding" label="B" min={0} value={pad(p.bottom)} onChange={(v) => set({ bottom: v })} />
          </Bindable>
          <Bindable nodes={nodes} path="autoLayout.padding.left">
            <NumberInput ariaLabel="Left padding" label="L" min={0} value={pad(p.left)} onChange={(v) => set({ left: v })} />
          </Bindable>
        </div>
        <IconButton label="Horizontal and vertical padding" icon={<IconPaddingSides />} size="sm" active onClick={() => setSides(false)} />
      </div>
    );
  }
  return (
    <div className="al-pad">
      <div className="grid2">
        <Bindable nodes={nodes} path={["autoLayout.padding.left", "autoLayout.padding.right"]}>
        <NumberInput
          ariaLabel="Horizontal padding"
          label={<IconPaddingX />}
          min={0}
          value={mixed || p.left !== p.right ? "mixed" : p.left}
          onChange={(v) => setAutoLayout(ids, { paddingLeft: v, paddingRight: v })}
        />
        </Bindable>
        <Bindable nodes={nodes} path={["autoLayout.padding.top", "autoLayout.padding.bottom"]}>
        <NumberInput
          ariaLabel="Vertical padding"
          label={<IconPaddingY />}
          min={0}
          value={mixed || p.top !== p.bottom ? "mixed" : p.top}
          onChange={(v) => setAutoLayout(ids, { paddingTop: v, paddingBottom: v })}
        />
        </Bindable>
      </div>
      <IconButton label="Padding per side" icon={<IconPaddingSides />} size="sm" onClick={() => setSides(true)} />
    </div>
  );
}

function LayoutSettings({ frames, ids }: { frames: AutoFrame[]; ids: NodeId[] }) {
  const al = frames[0]!.autoLayout;
  const mode = same(frames, (n) => n.autoLayout!.mode);
  const vertical = mode === "vertical";
  const between = frames.every((n) => n.autoLayout.wrapAlign === "spaceBetween");
  return (
    <Popover>
      <PopoverTrigger asChild>
        <IconButton label="Auto layout settings" icon={<IconAdjust />} size="sm" />
      </PopoverTrigger>
      <PopoverContent className="fx-pop al-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        <div className="fx-pop__head">
          <span className="fx-pop__title">Auto layout settings</span>
          <PopoverClose asChild>
            <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} />
          </PopoverClose>
        </div>
        <div className="fx-pop__body">
          <div className="fx-pop__row">
            <span className="fx-pop__label">Strokes</span>
            <Select
              ariaLabel="Strokes"
              value={al.strokesInLayout ? "included" : "excluded"}
              options={[
                { value: "excluded", label: "Excluded" },
                { value: "included", label: "Included" },
              ]}
              onChange={(v) => setAutoLayout(ids, { strokesInLayout: v === "included" })}
            />
          </div>
          <div className="fx-pop__row">
            <span className="fx-pop__label">Canvas stacking</span>
            <Select
              ariaLabel="Canvas stacking"
              value={al.reverseZ ? "first" : "last"}
              options={[
                { value: "last", label: "Last on top" },
                { value: "first", label: "First on top" },
              ]}
              onChange={(v) => setAutoLayout(ids, { reverseZ: v === "first" })}
            />
          </div>
          {mode === "grid" ? (
            <div className="fx-pop__row">
              <span className="fx-pop__label">Cell alignment</span>
              <AlignGrid al={al} ids={ids} />
            </div>
          ) : null}
          {mode === "horizontal" ? (
            <label className="al-pop__check">
              <input type="checkbox" checked={al.crossAlign === "baseline"} onChange={(e) => setAutoLayout(ids, { crossAlign: e.target.checked ? "baseline" : "start" })} />
              <span>Align text baselines</span>
            </label>
          ) : null}
          {(mode === "horizontal" || vertical) && frames.every((n) => n.autoLayout.wrap) ? (
            <>
              <div className="fx-pop__row">
                <span className="fx-pop__label">{vertical ? "Column gap" : "Row gap"}</span>
                <Bindable nodes={frames} path="autoLayout.crossGap">
                  <NumberInput
                    ariaLabel={vertical ? "Space between columns" : "Space between rows"}
                    label={vertical ? <IconWidth /> : <IconHeight />}
                    min={0}
                    value={between ? "mixed" : same(frames, (n) => n.autoLayout!.crossGap)}
                    mixedLabel={between ? "Auto" : undefined}
                    onChange={(v) => setAutoLayout(ids, { crossGap: v })}
                  />
                </Bindable>
              </div>
              <div className="fx-pop__row">
                <span className="fx-pop__label">{vertical ? "Columns" : "Rows"}</span>
                <Select
                  ariaLabel={vertical ? "Align columns" : "Align rows"}
                  value={al.wrapAlign}
                  options={[
                    { value: "start", label: vertical ? "Left" : "Top" },
                    { value: "center", label: "Center" },
                    { value: "end", label: vertical ? "Right" : "Bottom" },
                    { value: "spaceBetween", label: "Space between" },
                  ]}
                  onChange={(v) => setAutoLayout(ids, { wrapAlign: v })}
                />
              </div>
            </>
          ) : null}
        </div>
      </PopoverContent>
    </Popover>
  );
}

function AutoLayoutFields({ frames, ids, clip }: { frames: AutoFrame[]; ids: NodeId[]; clip: ReactNode }) {
  const al = frames[0]!.autoLayout;
  const dir = same(frames, (n) => direction(n.autoLayout!));
  const mode = same(frames, (n) => n.autoLayout!.mode);
  const mixed = same(frames, (n) => JSON.stringify(n.autoLayout!.padding)) === "mixed";
  const between = frames.every((n) => n.autoLayout.mainAlign === "spaceBetween");
  const vertical = al.mode === "vertical";
  return (
    <>
      <div className="seg-row al-dir">
        <div className="seg" role="radiogroup" aria-label="Direction">
          {DIRECTIONS.map((d) => (
            <IconButton
              key={d.value}
              label={d.label}
              icon={d.icon}
              size="sm"
              role="radio"
              aria-checked={dir === d.value}
              active={dir === d.value}
              onClick={() => {
                if (dir === d.value) return;
                if (d.value === "wrap") setAutoLayout(ids, { mode: mode === "vertical" ? "vertical" : "horizontal", wrap: true });
                else if (d.value === "grid") setAutoLayout(ids, { mode: "grid" });
                else setAutoLayout(ids, { mode: d.value, wrap: false });
              }}
            />
          ))}
        </div>
        <LayoutSettings frames={frames} ids={ids} />
      </div>
      {mode === "grid" ? (
        <GridFields frames={frames} ids={ids} />
      ) : mode === "mixed" ? null : (
        <div className="al-row">
          <AlignGrid al={al} ids={ids} />
          <div className="al-gap">
            <Bindable nodes={frames} path="autoLayout.gap">
            <NumberInput
              ariaLabel={vertical ? "Vertical gap between items" : "Horizontal gap between items"}
              label={vertical ? <IconHeight /> : <IconWidth />}
              value={between ? "mixed" : same(frames, (n) => n.autoLayout!.gap)}
              mixedLabel={between ? "Auto" : undefined}
              onChange={(v) => setAutoLayout(ids, { gap: v })}
            />
            </Bindable>
            <IconButton
              label={between ? "Gap: Auto (space between) — click for a fixed gap" : "Gap: Auto (space between)"}
              icon={vertical ? <IconGapY /> : <IconGapX />}
              size="sm"
              active={between}
              aria-pressed={between}
              onClick={() => setAutoLayout(ids, { mainAlign: between ? "start" : "spaceBetween" })}
            />
          </div>
          {/* Q-03 717:1: Clip content sits under the gap, beside the alignment matrix. */}
          {clip}
        </div>
      )}
      {mode === "grid" || mode === "mixed" ? clip : null}
      <PaddingFields key={ids.join()} al={al} ids={ids} mixed={mixed} nodes={frames} />
    </>
  );
}

/* ---------- The section ---------- */

export function LayoutSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  // Re-render when a parent's auto layout changes (Fill availability, absolute toggle).
  useDoc((s) => ids.map((id) => {
    const n = s.doc?.get(id);
    return n && s.doc ? !!flowParent(s.doc, n) : false;
  }), sameItems);
  const frames = nodes.filter((n) => frameLike(n));
  const allFrames = frames.length === nodes.length;
  const alFrames = nodes.filter(hasAutoLayout);
  const allAuto = alFrames.length === nodes.length;
  const lines = nodes.every((n) => n.kind === "line");
  const clip = same(frames.length ? frames : nodes, (n) => n.clipsContent);
  // Layers in the flow of grid frames place themselves in its cells (P4.4a).
  const doc = docSnapshot().doc;
  const inGrid = !!doc && nodes.every((n) => !n.layout?.absolute && n.parent && doc.get(n.parent)?.autoLayout?.mode === "grid" && frameLike(doc.get(n.parent)));

  const actions = allAuto ? (
    <IconButton label="Remove auto layout" shortcut="Alt+Shift+A" icon={<IconMinus />} size="sm" onClick={() => void run({ command: "autoLayout.remove", args: { ids: [...ids] } })} />
  ) : alFrames.length === 0 ? (
    <IconButton label="Add auto layout" shortcut="Shift+A" icon={<IconPlus />} size="sm" onClick={() => void run({ command: "autoLayout.add", args: { ids: [...ids] } }, { select: true })} />
  ) : null;

  const clipCheck = allFrames ? (
        <label className="layout-check">
          <input
            type="checkbox"
            checked={clip === true}
            ref={(el) => {
              if (el) el.indeterminate = clip === "mixed";
            }}
            onChange={(e) => void run({ command: "node.setProperties", args: { ids: [...ids], properties: { clipsContent: e.target.checked } } })}
          />
          <span>Clip content</span>
        </label>
  ) : null;

  return (
    <Section title={allAuto ? "Auto layout" : "Layout"} actions={actions}>
      {allAuto ? <AutoLayoutFields frames={alFrames} ids={ids} clip={clipCheck} /> : null}
      {allFrames && alFrames.length === 0 ? (
        // A frame without auto layout offers the flows: one click adds auto layout that way (Figma, UF2.17).
        <div className="seg-row al-dir">
          <div className="seg" role="radiogroup" aria-label="Add auto layout">
            {DIRECTIONS.filter((d) => d.value !== "wrap").map((d) => (
              <IconButton
                key={d.value}
                label={`Add ${d.label.toLowerCase()}`}
                icon={d.icon}
                size="sm"
                role="radio"
                aria-checked={false}
                onClick={() => void run({ command: "autoLayout.add", args: { ids: [...ids], mode: d.value } }, { select: true })}
              />
            ))}
          </div>
        </div>
      ) : null}
      {lines ? null : (
        <div className="grid2 size-row">
          <SizeField nodes={nodes} ids={ids} axis="h" />
          <SizeField nodes={nodes} ids={ids} axis="v" />
        </div>
      )}
      {lines ? null : <MinMaxRow nodes={nodes} ids={ids} />}
      {inGrid ? <GridCellFields nodes={nodes} ids={ids} /> : null}
      {allAuto ? null : clipCheck}
    </Section>
  );
}
