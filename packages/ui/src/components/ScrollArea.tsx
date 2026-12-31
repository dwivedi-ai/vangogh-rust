import { forwardRef, useCallback, useEffect, useRef, type ReactNode } from "react";

export interface ScrollAreaProps {
  children: ReactNode;
  className?: string;
  viewportClassName?: string;
}

/**
 * The same native scroller owns wheel, touch, keyboard and programmatic scrolling. The root says which
 * edges clip content (data-more="up", "down" or "up down") so a surface can mark them; nothing moves.
 */
export const ScrollArea = forwardRef<HTMLDivElement, ScrollAreaProps>(function ScrollArea(
  { children, className, viewportClassName }, ref,
) {
  const own = useRef<HTMLDivElement | null>(null);
  const edges = useCallback(() => {
    const v = own.current;
    const root = v?.parentElement;
    if (!v || !root) return;
    const more = [v.scrollTop > 0.5 ? "up" : "", v.scrollTop + v.clientHeight < v.scrollHeight - 0.5 ? "down" : ""].filter(Boolean).join(" ");
    if ((root.dataset.more ?? "") !== more) {
      if (more) root.dataset.more = more;
      else delete root.dataset.more;
    }
  }, []);
  useEffect(() => {
    const v = own.current;
    if (!v || typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(edges);
    watch.observe(v);
    if (v.firstElementChild) watch.observe(v.firstElementChild);
    edges();
    return () => watch.disconnect();
  }, [edges]);
  const setRef = useCallback((el: HTMLDivElement | null) => {
    own.current = el;
    if (typeof ref === "function") ref(el);
    else if (ref) ref.current = el;
  }, [ref]);
  return (
    <div className={["bui-scroll", className].filter(Boolean).join(" ")}>
      <div ref={setRef} className={["bui-scroll__viewport", viewportClassName].filter(Boolean).join(" ")} onScroll={edges}>
        {children}
      </div>
    </div>
  );
});
