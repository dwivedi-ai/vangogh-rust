import { overlayMetrics } from "@vangogh/ui";
import { Menu, MenuContent, MenuItem, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger, Tooltip } from "@vangogh/ui";
import { IconChevronDown, IconGrid, IconSearch, IconShapes } from "@vangogh/ui/icons";
import { useApp } from "../state/app";
import { compactDock, dockTier, useEditorWidth, type DockTier } from "./responsive";
import type { KeyboardEvent } from "react";
import { useNavigate } from "../navigation";
import { useEditor } from "../editor/store";
import { importFiles } from "../editor/clipboard/transfer";
import { fileGuard } from "../editor/doc/actions";

import { MORE_ICON, TOOLS, toolIcon, type ToolId } from "./tools";
import type { ToolbarSet } from "./toolbar";
import { pickFiles } from "../lib/files";

/** Run a toolbar action (tools that don't become "active"). */
export function useToolAction() {
  const navigate = useNavigate();
  return (id: ToolId) => {
    const s = useEditor.getState();
    switch (id) {
      case "ask-ai":
        s.setQuickPrompt(true);
        break;
      case "dev-mode":
        s.setRightTab("inspect");
        break;
      case "toolbar-settings":
        void navigate({ to: "/settings/$section", params: { section: "toolbar" } });
        break;
      case "image": {
        // Place image (⇧⌘K): SVGs import as vectors, other images as image fills.
        const current = fileGuard();
        void pickFiles(".svg,image/svg+xml,image/*").then((files) => {
          if (files.length && current()) void importFiles(files);
        });
        break;
      }
      default:
        s.setTool(id);
    }
  };
}

function ToolButton({ id, active, onClick, accent }: { id: ToolId; active: boolean; onClick: () => void; accent?: "ai" }) {
  const t = TOOLS[id];
  return (
    <Tooltip content={t.label} shortcut={t.shortcut}>
      <button type="button" className="tb-btn" aria-label={id === "hand" ? "Pan (Hand)" : id === "rect" ? "Shapes (Rectangle)" : t.label} aria-pressed={t.kind === "tool" ? active : undefined} data-tool={id} data-active={active || undefined} data-accent={accent} onClick={onClick}>
        {toolIcon(id, active)}
        <span className="tb-label">{id === "hand" ? "Pan" : id === "rect" ? "Shapes" : t.label}</span>
      </button>
    </Tooltip>
  );
}

/** F6 / Ctrl+F6 (Figma): keyboard focus to the toolbar, on the active tool. */
export function focusToolbar() {
  const bar = document.querySelector<HTMLElement>(".toolbar");
  (bar?.querySelector<HTMLElement>(".tb-btn[data-active]") ?? bar?.querySelector<HTMLElement>("button"))?.focus();
}

/** Arrows move between the toolbar's buttons; Esc gives the keyboard back to the canvas. */
function onToolbarKey(e: KeyboardEvent<HTMLDivElement>) {
  const buttons = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
  const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
  if (i < 0) return;
  const to = { ArrowRight: i + 1, ArrowDown: i + 1, ArrowLeft: i - 1, ArrowUp: i - 1, Home: 0, End: buttons.length - 1 }[e.key];
  if (to !== undefined) {
    e.preventDefault();
    e.stopPropagation();
    buttons[(to + buttons.length) % buttons.length]!.focus();
  } else if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    buttons[i]!.blur();
  } else if (e.key === "Enter" || e.key === " ") {
    // The button's own click; the editor's Enter (edit the selection) mustn't see it.
    e.stopPropagation();
  }
}

/** The dock for the editor's width and open drawer (see responsive.ts). */
export function Toolbar({ set }: { set: ToolbarSet }) {
  const width = useEditorWidth();
  const drawer = useEditor((s) => s.drawer);
  const tier = dockTier({ ...width, drawer });
  return tier === "full" ? <FullToolbar set={set} /> : <CompactToolbar set={set} tier={tier} />;
}

function CompactToolbar({ set, tier }: { set: ToolbarSet; tier: Exclude<DockTier, "full"> }) {
  const tool = useEditor((s) => s.tool);
  const setTool = useEditor((s) => s.setTool);
  const runAction = useToolAction();
  const dock = compactDock(set, tier);
  const activate = (id: ToolId) => (TOOLS[id].kind === "action" ? runAction(id) : setTool(id));
  const inMore = !dock.tools.includes(tool) && tool !== dock.ai;
  const item = (id: ToolId) => (
    <MenuItem key={id} icon={TOOLS[id].icon} shortcut={TOOLS[id].shortcut} onSelect={() => activate(id)}>
      {TOOLS[id].label}
    </MenuItem>
  );
  return (
    <div className="toolbar" data-tier={tier} role="toolbar" aria-label={`${set.name} tools`} aria-orientation="horizontal" data-overlay onKeyDown={onToolbarKey}>
      {dock.tools.map((id) => (
        <Tooltip key={id} content={TOOLS[id].label} shortcut={TOOLS[id].shortcut}>
          <button type="button" className="tb-btn" aria-label={TOOLS[id].label} aria-pressed={TOOLS[id].kind === "tool" ? tool === id : undefined} data-tool={id} data-active={tool === id || undefined} onClick={() => activate(id)}>
            {toolIcon(id, tool === id)}
          </button>
        </Tooltip>
      ))}
      <Menu>
        <Tooltip content="More tools">
          <MenuTrigger asChild>
            <button type="button" className="tb-btn" aria-label="More tools" data-active={(inMore && [...dock.featured, ...dock.rest].includes(tool)) || undefined}>
              <IconGrid />
            </button>
          </MenuTrigger>
        </Tooltip>
        <MenuContent side="top" align="end" sideOffset={overlayMetrics.toolbar} className="tb-more">
          {dock.featured.map(item)}
          {dock.rest.length ? (
            <MenuSub>
              <MenuSubTrigger icon={<IconShapes />}>Other tools</MenuSubTrigger>
              <MenuSubContent>{dock.rest.map(item)}</MenuSubContent>
            </MenuSub>
          ) : null}
          <MenuSeparator />
          <MenuItem icon={<IconSearch />} onSelect={() => useApp.getState().setCommandOpen(true)}>Find tools and actions</MenuItem>
        </MenuContent>
      </Menu>
      {dock.ai ? (
        <Tooltip content={TOOLS[dock.ai].label} shortcut={TOOLS[dock.ai].shortcut}>
          <button type="button" className="tb-btn" aria-label={TOOLS[dock.ai].label} data-accent="ai" onClick={() => activate(dock.ai!)}>
            <span className="pixel-companion" aria-hidden />
          </button>
        </Tooltip>
      ) : null}
    </div>
  );
}

function FullToolbar({ set }: { set: ToolbarSet }) {
  const tool = useEditor((s) => s.tool);
  const choice = useEditor((s) => s.dropdownChoice);
  const setTool = useEditor((s) => s.setTool);
  const runAction = useToolAction();
  const activate = (id: ToolId, group?: string) => {
    if (TOOLS[id].kind === "action") return runAction(id);
    setTool(id, group);
    // Picked from the keyboard (Enter/Space): the keyboard goes back to the canvas, ready to draw.
    const el = document.activeElement as HTMLElement | null;
    if (el?.closest(".toolbar") && el.matches(":focus-visible")) el.blur();
  };

  return (
    <div className="toolbar" role="toolbar" aria-label={`${set.name} tools`} aria-orientation="horizontal" data-overlay onKeyDown={onToolbarKey}>
      {set.groups.map((g, i) => {
        if (g.kind === "separator") return <span key={i} className="tb-sep" aria-hidden="true" />;
        if (g.kind === "single") {
          const id = g.items[0];
          return <ToolButton key={i} id={id} active={tool === id} accent={g.accent} onClick={() => activate(id)} />;
        }
        const key = `${set.id}:${i}`;
        if (g.kind === "overflow") {
          return (
            <Menu key={i}>
              <Tooltip content={g.label}>
                <MenuTrigger asChild>
                  <button type="button" className="tb-btn" aria-label={g.label} data-group={g.label === "AI tools" ? "ai" : undefined} data-active={g.items.includes(tool) || undefined}>
                    {g.label === "AI tools" ? TOOLS["select-elements"].icon : MORE_ICON}
                    <span className="tb-label">{g.label}</span>
                  </button>
                </MenuTrigger>
              </Tooltip>
              <MenuContent side="top" align="end" sideOffset={overlayMetrics.toolbar}>
                {g.items.map((id) => (
                  <MenuItem key={id} icon={TOOLS[id].icon} shortcut={TOOLS[id].shortcut} onSelect={() => activate(id)}>
                    {TOOLS[id].label}
                  </MenuItem>
                ))}
              </MenuContent>
            </Menu>
          );
        }
        // Dropdown: show the active (or last used) tool of the group, with a chevron menu.
        const current = g.items.includes(tool) ? tool : (choice[key] ?? g.items[0]!);
        return (
          <div key={i} className="tb-split">
            <ToolButton id={current} active={tool === current} onClick={() => activate(current, key)} />
            <Menu>
              <MenuTrigger asChild>
                <button type="button" className="tb-chev" aria-label={`${g.label} options`}>
                  <IconChevronDown />
                </button>
              </MenuTrigger>
              <MenuContent side="top" align="start" sideOffset={overlayMetrics.toolbar}>
                {g.items.map((id) => (
                  <MenuItem key={id} icon={TOOLS[id].icon} shortcut={TOOLS[id].shortcut} onSelect={() => activate(id, key)}>
                    {TOOLS[id].label}
                  </MenuItem>
                ))}
              </MenuContent>
            </Menu>
          </div>
        );
      })}
    </div>
  );
}
