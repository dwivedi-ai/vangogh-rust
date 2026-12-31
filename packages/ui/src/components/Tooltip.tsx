import { overlayMetrics } from "../theme/metrics";
import * as RT from "@radix-ui/react-tooltip";
import { useEffect, useLayoutEffect, useRef, useState, type FocusEvent, type ReactNode } from "react";
import { focusIsGivenBack } from "./focusReturn";
import { Kbd } from "./Kbd";

export const TooltipProvider = ({ children }: { children: ReactNode }) => (
  <RT.Provider delayDuration={overlayMetrics.tooltipDelay} skipDelayDuration={overlayMetrics.tooltipSkip}>
    {children}
  </RT.Provider>
);

export interface TooltipProps {
  content: ReactNode;
  shortcut?: string;
  /** The shortcut isn't a customizable hotkey (never remapped). */
  shortcutFixed?: boolean;
  side?: "top" | "right" | "bottom" | "left";
  children: ReactNode;
}

const notGivenBack = (e: FocusEvent) => { if (focusIsGivenBack()) e.preventDefault(); };

export function Tooltip({ content, shortcut, shortcutFixed, side = "top", children }: TooltipProps) {
  return (
    <RT.Root>
      <RT.Trigger asChild onFocus={notGivenBack}>{children}</RT.Trigger>
      <RT.Portal>
        <RT.Content className="bui-tooltip" side={side} sideOffset={overlayMetrics.float} collisionPadding={overlayMetrics.edge}>
          <span>{content}</span>
          {shortcut ? <Kbd shortcut={shortcut} fixed={shortcutFixed} /> : null}
        </RT.Content>
      </RT.Portal>
    </RT.Root>
  );
}

/** Where a middle cut goes: keep the last word (a colour, a version, "trustworthy") after the ellipsis. */
function splitTail(text: string): [string, string] {
  const at = text.trimEnd().lastIndexOf(" ");
  if (at <= 0 || text.length - at > 24) return [text, ""];
  return [text.slice(0, at), text.slice(at)];
}

export interface OverflowTextProps {
  text: string;
  /** Cut in the middle and keep the end, where the distinguishing word is (M-01 §6). */
  middle?: boolean;
  className?: string;
}

/**
 * A one-line label that truncates and, only when it is cut, shows its full text in a tooltip after the
 * shared delay: on pointer hover or keyboard focus of the row it labels. The text stays whole in the
 * DOM, so the row's accessible name is the full label whatever is visible.
 */
export function OverflowText({ text, middle, className }: OverflowTextProps) {
  const ref = useRef<HTMLSpanElement>(null);
  const [open, setOpen] = useState(false);
  const [head, tail] = middle ? splitTail(text) : [text, ""];
  // A middle cut ends on a whole word ("Make the pay button… trustworthy"), measured before paint;
  // CSS's character ellipsis stays as the fallback where text can't be measured.
  const [shown, setShown] = useState(head);
  const cutByWords = useRef(false);
  useLayoutEffect(() => {
    const el = ref.current;
    const [h, t] = [el?.children[0] as HTMLElement | undefined, el?.children[1] as HTMLElement | undefined];
    if (!el || !h || !t) return;
    const ctx = typeof document === "undefined" ? null : document.createElement("canvas").getContext("2d");
    if (!ctx) return;
    const fit = () => {
      const cs = getComputedStyle(h);
      ctx.font = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`; // the shorthand can serialize empty
      const room = el.clientWidth - t.offsetWidth;
      const words = head.split(" ");
      let next = head;
      if (ctx.measureText(head).width > room + 0.5) {
        for (let k = words.length - 1; k > 0; k--) {
          const candidate = `${words.slice(0, k).join(" ").replace(/[\s,.;:·-]+$/, "")}…`;
          if (ctx.measureText(candidate).width <= room + 0.5) { next = candidate; break; }
        }
      }
      cutByWords.current = next !== head;
      setShown(next);
    };
    fit();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(fit);
    watch.observe(el);
    return () => watch.disconnect();
  }, [head, tail]);
  useEffect(() => {
    const el = ref.current;
    const host = el?.closest<HTMLElement>('[role^="menuitem"], [role="option"], button, a, [tabindex]') ?? el;
    if (!el || !host) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const cut = () => cutByWords.current || [el, ...el.children].some((e) => e.scrollWidth > e.clientWidth + 0.5);
    const show = () => { clearTimeout(timer); if (cut()) timer = setTimeout(() => setOpen(true), overlayMetrics.tooltipDelay); };
    const hide = () => { clearTimeout(timer); setOpen(false); };
    const events: [string, () => void][] = [["pointerenter", show], ["focus", show], ["pointerleave", hide], ["blur", hide], ["pointerdown", hide], ["keydown", hide]];
    for (const [name, fn] of events) host.addEventListener(name, fn);
    return () => { clearTimeout(timer); for (const [name, fn] of events) host.removeEventListener(name, fn); };
  }, []);
  return (
    <RT.Root open={open} onOpenChange={(next) => { if (!next) setOpen(false); }}>
      <RT.Trigger asChild>
        <span ref={ref} className={["bui-overflow", className].filter(Boolean).join(" ")} data-middle={tail ? "" : undefined} data-tooltip={text}>
          {tail ? (
            <>
              <span className="bui-overflow__head" aria-hidden={shown !== head || undefined}>{shown}</span>
              <span className="bui-overflow__tail" aria-hidden={shown !== head || undefined}>{tail}</span>
              {shown !== head ? <span className="u-sr-only">{text}</span> : null}
            </>
          ) : text}
        </span>
      </RT.Trigger>
      <RT.Portal>
        <RT.Content className="bui-tooltip" side="top" sideOffset={overlayMetrics.float} collisionPadding={overlayMetrics.edge}>
          {text}
        </RT.Content>
      </RT.Portal>
    </RT.Root>
  );
}
