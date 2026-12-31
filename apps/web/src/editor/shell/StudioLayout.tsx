import { Button, Kbd, maxWidthQuery, editorMetrics, IconButton } from "@vangogh/ui";
import { IconContract, IconPanelLeft, IconPanelRight } from "@vangogh/ui/icons";
import { CHORDS } from "../../lib/shortcuts";
import { useEffect, useLayoutEffect, useRef, type CSSProperties, type ReactNode } from "react";
import { drawerOverlays, useEditorWidth } from "../../toolbar/responsive";
import { useEditor } from "../store";
import { toggleUiVisibility } from "../doc/actions";
import { usePageBackground } from "../canvas/pageBackground";
import { colorToCss } from "../paint/color";

export function StudioLayout({ children }: { children: ReactNode }) {
  const left = useEditor(s => s.leftWidth);
  const right = useEditor(s => s.rightWidth);
  const collapsed = useEditor(s => s.leftCollapsed);
  const hidden = useEditor(s => s.uiHidden);
  const drawer = useEditor(s => s.drawer);
  const { narrow, small } = useEditorWidth();
  const overlay = drawerOverlays(drawer, narrow, small);
  useDrawerFocus(drawer, overlay);
  const layout = {
    "--left": left === editorMetrics.layers ? "var(--ui-editor-layers)" : left + "px",
    "--right": right === editorMetrics.inspector ? "var(--ui-editor-inspector)" : right + "px",
  } as CSSProperties;
  useEffect(() => {
    const changed = () => useEditor.setState({ drawer: null });
    // A soft keyboard or a short-window resize must not close the active composer.
    const modes = [editorMetrics.narrow, editorMetrics.small].map(maxWidthQuery);
    modes.forEach(mode => mode.addEventListener("change", changed));
    return () => modes.forEach(mode => mode.removeEventListener("change", changed));
  }, []);
  return (
    <div className="editor" data-ui-hidden={hidden || undefined} style={layout}
      data-collapsed={collapsed || undefined} data-drawer={drawer}>
      {children}
      {/* A drawer over the canvas: a press on the exposed canvas closes it and selects nothing. */}
      {overlay && <div className="drawer-scrim" aria-hidden onPointerDown={e => {
        e.preventDefault();
        e.stopPropagation();
        useEditor.setState({ drawer: null });
      }} />}
      {/* The way back from Hide UI stays visible, with its shortcut. */}
      {hidden && <Button className="studio-exit" icon={<IconContract />} onClick={toggleUiVisibility}>Show UI<Kbd shortcut={CHORDS.hideUi} /></Button>}
    </div>
  );
}

/** Closing a drawer gives the focus back to what opened it, unless the person moved on. */
function useDrawerFocus(drawer: "left" | "right" | null, overlay: boolean) {
  const opener = useRef<HTMLElement | null>(null);
  const prev = useRef(drawer);
  useLayoutEffect(() => {
    const was = prev.current;
    prev.current = drawer;
    if (drawer && !was) {
      if (!overlay) return;
      const active = document.activeElement;
      opener.current = active instanceof HTMLElement && active !== document.body ? active : null;
    } else if (!drawer && was) {
      const active = document.activeElement;
      const lost = !active || active === document.body || !!active.closest(".left-panel, .right-panel");
      if (lost && opener.current?.isConnected) opener.current.focus({ preventScroll: true });
      opener.current = null;
    }
    // Only the drawer state drives this; `overlay` is read when it opens.
  }, [drawer]);
}

export function PanelToggle({ side }: { side: "left" | "right" }) {
  const drawer = useEditor(s => s.drawer);
  return <IconButton label={`Toggle ${side} panel`} shortcut={side === "left" ? "Mod+Shift+\\" : undefined}
    icon={side === "left" ? <IconPanelLeft /> : <IconPanelRight />} tooltipSide="bottom" className={`panel-toggle panel-toggle--${side}`}
    active={side === "left" ? drawer === "left" : drawer === "right"}
    onClick={() => {
      if (side === "right") {
        useEditor.setState({ drawer: drawer === side ? null : side });
      } else useEditor.getState().toggleLeft();
    }} />;
}

export function PanelResize({ side }: { side: "left" | "right" }) {
  const left = side === "left";
  const width = useEditor(s => left ? s.leftWidth : s.rightWidth);
  const resize = useEditor(s => left ? s.setLeftWidth : s.setRightWidth);
  const start = useRef<number | null>(null);
  const sign = left ? 1 : -1;
  return <div className="resize-handle" data-side={side} role="separator" aria-orientation="vertical"
    aria-label={`Resize ${side} panel`} aria-valuenow={width} aria-valuemin={left ? editorMetrics.min : editorMetrics.inspector} aria-valuemax={editorMetrics.max}
    tabIndex={0}
    onPointerDown={e => {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      start.current = e.clientX - sign * (e.currentTarget.parentElement?.clientWidth ?? width);
    }}
    onPointerMove={e => { if (start.current !== null) resize(sign * (e.clientX - start.current)); }}
    onLostPointerCapture={() => { start.current = null; }}
    onDoubleClick={() => resize(left ? editorMetrics.layers : editorMetrics.inspector)}
    onKeyDown={e => {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.stopPropagation();
      e.preventDefault();
      resize(width + sign * (e.key === "ArrowLeft" ? -editorMetrics.step : editorMetrics.step));
    }} />;
}

/** The canvas column. The band under the floating toolbar continues the page colour. */
export function EditorCenter({ children }: { children: ReactNode }) {
  const pageId = useEditor(s => s.pageId);
  const background = usePageBackground(pageId);
  return <div className="editor__center" style={background ? { background: colorToCss(background) } : undefined}>{children}</div>;
}
