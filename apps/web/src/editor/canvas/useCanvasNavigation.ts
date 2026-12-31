import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { isMac } from "../../lib/hotkeys";
import { useEditor } from "../store";
import { canvasSize, currentView, fitPageFirstView, fitSelection, pendingFocus, restoreView, zoomAround } from "./viewport";
import { rememberedView, rememberView } from "./viewMemory";

/** Keep viewport sizing and wheel input bound to the current page. */
export function useCanvasNavigation(rootRef: RefObject<HTMLDivElement | null>, fileId: string, pageId: string | null, pageExists: boolean) {
  const fitted = useRef<string | null>(null);
  const { setViewport } = useEditor.getState();
  // Track the canvas size; fit the page the first time it is shown.
  useLayoutEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const fit = () => {
      if (pageExists && pageId && fitted.current !== pageId && canvasSize.width > 10) {
        fitted.current = pageId;
        if (pendingFocus.id && useEditor.getState().selection.includes(pendingFocus.id)) {
          pendingFocus.id = null;
          fitSelection();
        } else {
          // Reopen where the person left this page; fit only a page never seen here, or one whose
          // saved view no longer shows anything.
          const saved = rememberedView(fileId, pageId);
          if (!saved || !restoreView(saved)) fitPageFirstView();
        }
      }
    };
    // The tool dock floats over the canvas's bottom edge: what it covers is measured, not assumed.
    const dock = () => el.parentElement?.querySelector<HTMLElement>(":scope > .toolbar");
    const ro = new ResizeObserver(() => {
      const r = el.getBoundingClientRect();
      const d = dock();
      const covered = d && d.offsetParent ? Math.max(0, r.bottom - d.getBoundingClientRect().top) : 0;
      const resized = r.width !== canvasSize.width || r.height !== canvasSize.height;
      canvasSize.width = r.width;
      canvasSize.height = r.height;
      canvasSize.dock = covered;
      // A resize can expose culled labels without changing zoom or pan.
      if (resized && pageExists && pageId && fitted.current === pageId) setViewport({});
      else fit();
    });
    ro.observe(el);
    const d = dock();
    if (d) ro.observe(d);
    fit();
    return () => ro.disconnect();
  }, [rootRef, fileId, pageId, pageExists, setViewport]);

  // Remember the view once this page has its first view (never the store's placeholder).
  useEffect(() => {
    if (!pageId) return;
    return useEditor.subscribe((s, prev) => {
      if (s.viewport === prev.viewport || fitted.current !== pageId || s.pageId !== pageId || canvasSize.width <= 10) return;
      rememberView(fileId, pageId, currentView());
    });
  }, [fileId, pageId]);

  // Wheel: pan, or zoom at the cursor with Ctrl/⌘ (trackpad pinch arrives as ctrl+wheel).
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    let frame: number | null = null;
    const queue: WheelEvent[] = [];
    const flush = () => {
      frame = null;
      let v = useEditor.getState().viewport;
      const rect = el.getBoundingClientRect();
      for (const event of queue) {
        const unit = event.deltaMode === 1 ? 20 : event.deltaMode === 2 ? rect.height : 1;
        const dx = event.deltaX * unit;
        const dy = event.deltaY * unit;
        if (event.ctrlKey || event.metaKey) {
          v = zoomAround(v, v.zoom * Math.exp(-dy * 0.0025), event.clientX - rect.left, event.clientY - rect.top);
        } else {
          const horizontal = event.shiftKey && !dx;
          v = { ...v, panX: v.panX - (horizontal ? dy : dx), panY: v.panY - (horizontal ? 0 : dy) };
        }
      }
      queue.length = 0;
      setViewport(v);
    };
    const onWheel = (e: WheelEvent) => {
      if ((e.target as HTMLElement).closest(".cv-text-editor")) return;
      e.preventDefault();
      queue.push(e);
      if (frame === null) frame = requestAnimationFrame(flush);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheel);
      if (frame !== null) cancelAnimationFrame(frame);
    };
  }, [rootRef, setViewport, fileId, pageId]);
}

/** Alt measures, Space pans, Z zooms. Losing focus releases all temporary tools. */
export function useCanvasKeys(gesture: RefObject<{ kind: string } | null>) {
  const [spaceHeld, setSpaceHeld] = useState(false);
  const [zoomHeld, setZoomHeld] = useState(false);
  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if (e.repeat) return;
      if (e.key === "Alt") useEditor.getState().setMeasuring(true);
      if ((e.target as HTMLElement)?.closest?.("input, textarea, [contenteditable]")) return;
      if (e.code === "Space") {
        e.preventDefault();
        setSpaceHeld(true);
      } else if (e.code === "KeyZ" && !e.metaKey && !e.ctrlKey && !e.shiftKey) {
        if (!(e.target as HTMLElement)?.closest?.('[role="menu"], [role="dialog"]')) setZoomHeld(true);
      }
    };
    const up = (e: KeyboardEvent) => {
      if (e.key === "Alt") useEditor.getState().setMeasuring(false);
      if (e.code === "Space") setSpaceHeld(false);
      if (e.code === "KeyZ") setZoomHeld(false);
    };
    const blur = () => {
      useEditor.getState().setMeasuring(false);
      setSpaceHeld(false);
      setZoomHeld(false);
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("blur", blur);
    };
  }, []);

  // While dragging layers: S (Windows/Linux) suspends snapping — ⌃ on macOS comes with the pointer
  // events — and Space keeps them out of frames (Figma M6, M14); while drawing, Space moves the
  // shape being drawn. Neither reaches the tool
  // shortcuts or the temporary hand while the drag lasts.
  const dragKeys = useRef({ noSnap: false, noNest: false });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const g = gesture.current;
      const down = e.type === "keydown";
      if (!down) {
        if (e.code === "KeyS") dragKeys.current.noSnap = false;
        if (e.code === "Space") dragKeys.current.noNest = false;
      }
      if (!g || (g.kind !== "move" && g.kind !== "resize" && g.kind !== "create" && g.kind !== "text")) return;
      if (e.code === "KeyS" && !isMac && !e.metaKey && !e.ctrlKey && !e.altKey) dragKeys.current.noSnap = down;
      else if (e.code === "Space") dragKeys.current.noNest = down;
      else return;
      e.preventDefault();
      e.stopImmediatePropagation();
    };
    const reset = () => (dragKeys.current = { noSnap: false, noNest: false });
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onKey, true);
    window.addEventListener("blur", reset);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onKey, true);
      window.removeEventListener("blur", reset);
    };
  }, [gesture]);
  const noSnap = (e: { ctrlKey: boolean }) => (isMac ? e.ctrlKey : dragKeys.current.noSnap);
  return { spaceHeld, zoomHeld, dragKeys, noSnap };
}
