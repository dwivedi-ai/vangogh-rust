import { menuMetrics, overlayMetrics } from "../theme/metrics";
import * as DM from "@radix-ui/react-dropdown-menu";
import * as CM from "@radix-ui/react-context-menu";
import { createContext, forwardRef, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentPropsWithoutRef, type ForwardedRef, type HTMLAttributes, type KeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { IconCheck, IconChevronDown, IconChevronRight, IconChevronUp, IconClose, IconSearch } from "../icons";
import { givingFocusBack } from "./focusReturn";
import { Kbd } from "./Kbd";

type Tone = "default" | "danger" | "ai";

interface ItemExtras {
  icon?: ReactNode;
  shortcut?: string;
  hint?: ReactNode;
  tone?: Tone;
}

function ItemBody({ icon, shortcut, hint, children, check }: ItemExtras & { children: ReactNode; check?: boolean }) {
  return (
    <>
      {icon !== undefined ? <span className="bui-menu__icon-slot">{icon}</span> : null}
      <span className="bui-menu__label-text">{children}</span>
      {hint ? <span className="bui-menu__hint">{hint}</span> : null}
      {shortcut ? <Kbd shortcut={shortcut} /> : null}
      {/* M-01: an option's check is trailing, in a slot reserved on every row so text never moves. */}
      {check ? <span className="bui-menu__check" aria-hidden="true"><IconCheck /></span> : null}
    </>
  );
}

/*
 * M-01 §6 growth and overflow. The rows scroll inside the surface; search (a header) stays pinned.
 * The list shows at most `rows` actionable rows (labels and separators are extra) and never more than
 * the window has room for, and it always ends on a whole row: what doesn't fit sits under a 16 px lane
 * whose chevron says "more this way". The bottom lane is reserved for as long as the list overflows, and
 * the top cue overlays rows already scrolled past, so scrolling never moves a row. The list is measured
 * in layout units (offsets, not boxes) so the entrance scale doesn't skew it, before the first paint
 * and again when Radix places the surface or the rows change (a search filtering them).
 */
const ROW = '[role="menuitem"], [role="menuitemradio"], [role="menuitemcheckbox"], [role="option"]';

export interface FittedListProps extends Omit<HTMLAttributes<HTMLDivElement>, "onScroll"> {
  /** Actionable rows (menu items, options) shown before the list scrolls. */
  rows: number;
  /** The floating surface the list sits in: its max-height is the room, its other children are pinned. */
  surface: string;
}

export interface FitBox { top: number; bottom: number; /** An actionable row (labels, separators and headers are not). */ row: boolean }

/**
 * The list's height (M-01 §6): at most `rows` actionable rows, never more than `room` less the cue
 * lane, ending on the bottom of a whole actionable row (labels and separators don't count, and the
 * list never ends on one) plus the list's padding, and never past the next element's top, so no
 * sliver of the next row shows. `boxes` are in layout units, in order; Infinity = no cap.
 */
export function fitListHeight({ rows, boxes, pad, natural, room, lane }: { rows: number; boxes: FitBox[]; pad: number; natural: number; room: number; lane: number }): { over: boolean; max: number } {
  const actionable = boxes.filter((b) => b.row);
  const byRows = actionable.length > rows ? actionable[rows - 1]!.bottom + pad : Infinity;
  if (!(natural > byRows + 0.5 || natural > room + 0.5)) return { over: false, max: Infinity };
  const limit = Math.min(byRows, room - lane);
  const last = [...actionable].reverse().find((b) => b.bottom + pad <= limit + 0.5);
  let max = Math.max(limit, 0);
  if (last) {
    const next = boxes.find((b) => b.top >= last.bottom - 0.5 && b !== last);
    max = Math.min(last.bottom + pad, next ? next.top : Infinity);
  }
  return max >= natural - 0.5 ? { over: false, max: Infinity } : { over: true, max };
}

/**
 * A list that shows at most `rows` whole rows inside its floating surface, and scrolls the rest under
 * cue lanes (the M-01 overflow rules). Menus use it for their rows; the command palette for its results.
 */
export const FittedList = forwardRef<HTMLDivElement, FittedListProps>(function FittedList({ rows, surface: surfaceSel, className, children, ...rest }, forwarded) {
  const ref = useRef<HTMLDivElement | null>(null);
  const [edges, setEdges] = useState({ over: false, up: false, down: false });
  const first = useRef(true);
  const last = useRef<{ room: number; natural: number; over: boolean } | null>(null);
  const scrolled = (list: HTMLElement, over: boolean) => {
    const up = over && list.scrollTop > 0.5;
    const down = over && list.scrollTop + list.clientHeight < list.scrollHeight - 0.5;
    setEdges((e) => (e.over === over && e.up === up && e.down === down ? e : { over, up, down }));
  };
  useLayoutEffect(() => {
    const list = ref.current;
    const surface = list?.closest<HTMLElement>(surfaceSel);
    if (!list || !surface) return;
    const fit = () => {
      const s = getComputedStyle(surface);
      const pad = parseFloat(getComputedStyle(list).paddingBottom) || 0;
      // Everything in the surface that isn't the list: borders, a pinned header.
      const chrome = surface.offsetHeight - surface.clientHeight + [...surface.children].reduce((h, c) => (c === list.parentElement ? h : h + (c as HTMLElement).offsetHeight), 0);
      const boxes = [...list.querySelectorAll<HTMLElement>(`${ROW}, .bui-menu__label, .bui-menu__sep, [data-list-row]`)].map((e) => ({
        top: e.offsetTop,
        bottom: e.offsetTop + e.offsetHeight,
        row: e.matches(ROW),
      }));
      const natural = list.scrollHeight;
      const room = (parseFloat(s.maxHeight) || Infinity) - chrome;
      // Scrolled, a virtualized list renders other rows: keep the measure taken at the top while nothing else changed.
      const was = last.current;
      if (list.scrollTop > 0.5 && was && was.room === room && was.natural === natural) return scrolled(list, was.over);
      // The cue lane is read only when the list may overflow.
      const mayOverflow = natural > room + 0.5 || boxes.filter((b) => b.row).length > rows;
      const lane = mayOverflow ? parseFloat(s.getPropertyValue("--ui-menu-cue")) || 0 : 0;
      const { over, max } = fitListHeight({ rows, boxes, pad, natural, room, lane });
      list.style.maxHeight = Number.isFinite(max) ? `${max}px` : "";
      last.current = { room, natural, over };
      if (first.current && over) {
        // Open at the current choice: scroll it fully into view (once, when the list first overflows).
        first.current = false;
        const at = list.querySelector<HTMLElement>('[data-state="checked"]');
        if (at && at.offsetTop + at.offsetHeight + pad > list.clientHeight) list.scrollTop = at.offsetTop + at.offsetHeight + pad - list.clientHeight;
      }
      scrolled(list, over);
    };
    fit();
    const watch = new MutationObserver(fit);
    watch.observe(list, { childList: true, subtree: true });
    // Radix writes the room it found (the available height) on the popper wrapper's style.
    if (surface.parentElement) watch.observe(surface.parentElement, { attributes: true, attributeFilter: ["style"] });
    const resize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(fit);
    resize?.observe(surface);
    return () => { watch.disconnect(); resize?.disconnect(); };
  }, [rows, surfaceSel]);
  const page = (e: ReactPointerEvent, dir: 1 | -1) => {
    e.preventDefault();
    const list = ref.current;
    const row = list?.querySelector<HTMLElement>(ROW)?.offsetHeight ?? 0;
    list?.scrollBy({ top: dir * Math.max(row, list.clientHeight - row), behavior: "smooth" });
  };
  const setRef = useCallback((el: HTMLDivElement | null) => {
    ref.current = el;
    if (typeof forwarded === "function") forwarded(el);
    else if (forwarded) forwarded.current = el;
  }, [forwarded]);
  return (
    <div className="bui-menu__body" data-overflow={edges.over || undefined}>
      <div ref={setRef} className={className} onScroll={(e) => scrolled(e.currentTarget, edges.over)} {...rest}>
        {children}
      </div>
      {/* The cues also scroll a page when pressed (like a menu's scroll arrows); the keyboard and wheel need no help. */}
      <span className="bui-menu__scroll-button" data-edge="top" data-on={edges.up || undefined} aria-hidden="true" onPointerDown={(e) => page(e, -1)}><IconChevronUp /></span>
      {edges.over ? <span className="bui-menu__scroll-button" data-edge="bottom" data-on={edges.down || undefined} aria-hidden="true" onPointerDown={(e) => page(e, 1)}><IconChevronDown /></span> : null}
    </div>
  );
});

function MenuList({ rows = menuMetrics.rows, children }: { rows?: number; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const list = ref.current;
    if (!list) return;
    // Opened from the keyboard, focus starts on the first row; move it to the current choice.
    const frame = requestAnimationFrame(() => {
      const at = list.querySelector<HTMLElement>('[data-state="checked"]:not([data-disabled])');
      const active = document.activeElement;
      if (at && active instanceof HTMLElement && active !== at && active === list.querySelector(ROW)) at.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, []);
  // Arrow keys show the keyboard focus ring on options; the pointer shows a quiet hover.
  const nav = (mode: "keys" | "pointer") => {
    const surface = ref.current?.closest<HTMLElement>(".bui-menu");
    if (surface && surface.dataset.nav !== mode) surface.dataset.nav = mode;
  };
  return (
    <FittedList
      ref={ref}
      rows={rows}
      surface=".bui-menu"
      className="bui-menu__list"
      onKeyDown={(e) => { if (/^(Arrow|Home|End|Page)/.test(e.key)) nav("keys"); }}
      onPointerMove={() => nav("pointer")}
    >
      {children}
    </FittedList>
  );
}

/** A pinned search above a menu's rows (data lists from menuMetrics.searchAt items, fonts, the palette).
 * Typing stays in the field (no type-ahead); Down moves into the rows; the clear button keeps the query's place. */
export function MenuSearch({ value, onChange, placeholder, label }: { value: string; onChange: (value: string) => void; placeholder: string; label: string }) {
  const input = useRef<HTMLInputElement>(null);
  // Opening takes focus to the field, after Radix has placed it on the menu.
  useEffect(() => {
    const frame = requestAnimationFrame(() => input.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, []);
  const keys = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      e.currentTarget.closest(".bui-menu")?.querySelector<HTMLElement>(`:is(${ROW}):not([data-disabled])`)?.focus();
    } else if (e.key !== "Escape" && e.key !== "Tab") e.stopPropagation();
  };
  return (
    <div className="bui-menu__search">
      <IconSearch aria-hidden="true" />
      <input ref={input} type="search" value={value} placeholder={placeholder} aria-label={label} autoComplete="off" spellCheck={false} onChange={(e) => onChange(e.target.value)} onKeyDown={keys} />
      {value ? (
        <button type="button" className="bui-menu__clear" aria-label="Clear search" onClick={(e) => { onChange(""); (e.currentTarget.previousElementSibling as HTMLElement | null)?.focus(); }}>
          <IconClose aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}

interface ContentExtras {
  /** Pinned above the scrolling rows: a MenuSearch. */
  header?: ReactNode;
  /** Actionable rows shown before the list scrolls (menuMetrics.rows). */
  rows?: number;
}

/*
 * A menu that closes gives focus back (to its trigger, or to what had it before) in a 0 ms timer
 * after it unmounts (Radix's FocusScope). A press that lands in between has already decided where
 * focus goes: a canvas press blurs (picking a tool from the toolbar's Shapes menu and drawing at
 * once, when the page is busy), a field press focuses the field. The late restore took focus back
 * to the trigger, and the toolbar button then kept the next Esc (it gives the keyboard back to the
 * canvas) from deselecting. So a menu doesn't restore focus when a pointer went down after it closed.
 *
 * "Closed" is when the menu's open state turns false (the root notes it), not when the content
 * unmounts: a menu closed before its pop-in animation was seen to start stays mounted until that
 * animation ends (Radix's Presence), up to --ui-dur later, and a press in that time came after the close.
 *
 * The same holds for an action that moved focus itself (Rename opens a field and focuses it): the
 * restore runs only once the pop-out has played, and would take focus from the field. So the restore
 * happens only when focus was lost with the menu (it sat in the menu and fell to the body). While it
 * plays out the closing surface is inert: a pointer leaving one of its rows would otherwise focus it
 * (Radix's item leave), and keys would go to its type-ahead.
 */
let presses = 0;
let counting = false;

function countPresses() {
  if (!counting && typeof window !== "undefined") {
    counting = true;
    window.addEventListener("pointerdown", () => presses++, true);
  }
}

/**
 * A closing surface's name and description wiring, dropped while it fades out: aria-hidden keeps it
 * out of the accessibility tree, but lookups by label (a label's aria-labelledby) still reach it.
 */
export function closingLabels(closing: boolean | undefined): Record<string, undefined> {
  return closing ? { "aria-label": undefined, "aria-labelledby": undefined, "aria-describedby": undefined } : {};
}

/**
 * Escape while a surface plays its pop-out: Radix gives Escape only to the topmost layer, which is
 * still the closing surface, so the key never reached what is under it (Esc after picking a colour
 * format left the picker open). The fade ends at once instead (Presence unmounts on animationend),
 * before Radix's listeners run, and the key goes on to the layer below. Returns the surface's ref.
 */
export function useEscapeEndsFade<E extends HTMLElement>(closing: boolean | undefined, forwarded?: ForwardedRef<E>) {
  const el = useRef<E | null>(null);
  useEffect(() => {
    if (!closing) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      const node = el.current;
      if (e.key !== "Escape" || !node?.isConnected) return;
      const animationName = getComputedStyle(node).animationName;
      // Committed now (its layer gone too), so Radix's own listeners see the layer below on top.
      if (animationName && animationName !== "none") flushSync(() => node.dispatchEvent(Object.assign(new Event("animationend"), { animationName })));
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [closing]);
  return useCallback(
    (node: E | null) => {
      el.current = node;
      if (typeof forwarded === "function") forwarded(node);
      else if (forwarded) forwarded.current = node;
    },
    [forwarded],
  );
}

/** The press count when the menu last closed (null while open) and the open state, kept by the menu's root. */
interface Noted { closedAt: { current: number | null }; open: boolean }
const ClosedAt = createContext<Noted | null>(null);

/** Where focus goes as a menu's or popover's content unmounts: back to the trigger only if nothing took it. */
export function shouldRestoreFocus(container: Node | null, active: Element | null, pressesSinceClose: boolean): boolean {
  if (pressesSinceClose) return false;
  const moved = !!active && active !== active.ownerDocument.body && !(container?.contains(active) ?? false);
  return !moved;
}

/*
 * An action that moves focus (Rename opens a field) can't run in the item's onSelect: Radix runs it
 * before it closes the menu, while the open menu still traps focus. Deferring it to a timer is too
 * late: the browser handles input before timers, so keys typed straight after the click went nowhere.
 * `afterMenuClose` runs it as soon as the menu's close has committed (trap gone, surface inert), in
 * the same event; a timer is only the fallback for a choice that didn't close a menu of ours.
 */
let pendingAfterClose: (() => void) | null = null;

export function afterMenuClose(action: () => void) {
  pendingAfterClose = action;
  setTimeout(() => {
    if (pendingAfterClose !== action) return;
    pendingAfterClose = null;
    action();
  }, 0);
}

/** A root's open state, controlled here (or by the caller) so the close is noted as it happens. */
function useNotedOpen(open: boolean | undefined, defaultOpen: boolean | undefined, onOpenChange: ((open: boolean) => void) | undefined) {
  countPresses();
  const [own, setOwn] = useState(defaultOpen ?? false);
  const closedAt = useRef<number | null>(null);
  const change = useCallback(
    (next: boolean) => {
      closedAt.current = next ? null : presses;
      const action = next ? null : pendingAfterClose;
      const apply = () => {
        if (open === undefined) setOwn(next);
        onOpenChange?.(next);
      };
      if (!action) return apply();
      pendingAfterClose = null;
      flushSync(apply);
      action();
    },
    [open, onOpenChange],
  );
  const shown = open ?? own;
  const value = useMemo(() => ({ closedAt, open: shown }), [shown]);
  return { open: shown, onOpenChange: change, value };
}

function useCloseAutoFocusGuard<E extends HTMLElement>(ref: ForwardedRef<E>, onCloseAutoFocus?: (e: Event) => void) {
  countPresses();
  const own = useRef<number | null>(null);
  const closedAt = useContext(ClosedAt)?.closedAt ?? own;
  const setRef = useCallback(
    (el: E | null) => {
      // Content rendered without our root (or a root that unmounts with it): the unmount is the close.
      if (el) {
        if (closedAt === own) own.current = null;
      } else if (closedAt.current === null) closedAt.current = presses;
      if (typeof ref === "function") ref(el);
      else if (ref) ref.current = el;
    },
    [ref, closedAt],
  );
  const onClose = (e: Event) => {
    onCloseAutoFocus?.(e);
    const pressed = closedAt.current !== null && presses !== closedAt.current;
    const active = typeof document === "undefined" ? null : document.activeElement;
    if (!shouldRestoreFocus(e.currentTarget as Node | null, active, pressed)) e.preventDefault();
    givingFocusBack();
  };
  // A closing surface (still playing its pop-out) takes no focus and no keys, and is out of the accessibility tree.
  const inert = useContext(ClosedAt)?.open === false || undefined;
  return { ref: setRef, onCloseAutoFocus: onClose, inert };
}

/**
 * While its menu plays its pop-out, a row's hover handlers stay out of it: Radix focuses the row
 * as the pointer moves over it and the menu as the pointer leaves it, which would take focus from
 * what the chosen action focused (a rename field). Preventing the event's default skips them.
 */
function useClosingRow<P extends { onPointerMove?: (e: ReactPointerEvent<HTMLDivElement>) => void; onPointerLeave?: (e: ReactPointerEvent<HTMLDivElement>) => void }>(props: P): P {
  const closing = useContext(ClosedAt)?.open === false;
  if (!closing) return props;
  return {
    ...props,
    onPointerMove: (e: ReactPointerEvent<HTMLDivElement>) => { props.onPointerMove?.(e); e.preventDefault(); },
    onPointerLeave: (e: ReactPointerEvent<HTMLDivElement>) => { props.onPointerLeave?.(e); e.preventDefault(); },
  };
}

/* ---------- Dropdown menu ---------- */
export function Menu({ open, defaultOpen, onOpenChange, ...rest }: ComponentPropsWithoutRef<typeof DM.Root>) {
  const noted = useNotedOpen(open, defaultOpen, onOpenChange);
  return (
    <ClosedAt.Provider value={noted.value}>
      <DM.Root {...rest} open={noted.open} onOpenChange={noted.onOpenChange} />
    </ClosedAt.Provider>
  );
}
export const MenuTrigger = DM.Trigger;
export const MenuRadioGroup = DM.RadioGroup;
export const MenuSub = DM.Sub;

export const MenuContent = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof DM.Content> & ContentExtras>(function MenuContent(
  { className, sideOffset = overlayMetrics.menu, collisionPadding = overlayMetrics.edge, onCloseAutoFocus, header, rows, children, ...rest },
  ref,
) {
  const guard = useCloseAutoFocusGuard(ref, onCloseAutoFocus);
  const surface = useEscapeEndsFade(guard.inert, guard.ref);
  return (
    <DM.Portal>
      <DM.Content ref={surface} inert={guard.inert} aria-hidden={guard.inert} className={["bui-menu", className].filter(Boolean).join(" ")} sideOffset={sideOffset} collisionPadding={collisionPadding} onCloseAutoFocus={guard.onCloseAutoFocus} {...rest} {...closingLabels(guard.inert)}>
        {header}
        <MenuList rows={rows}>{children}</MenuList>
      </DM.Content>
    </DM.Portal>
  );
});

export const MenuItem = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof DM.Item> & ItemExtras>(function MenuItem(
  { icon, shortcut, hint, tone, children, className, ...rest },
  ref,
) {
  return (
    <DM.Item ref={ref} className={["bui-menu__item", className].filter(Boolean).join(" ")} data-tone={tone} {...useClosingRow(rest)}>
      <ItemBody icon={icon} shortcut={shortcut} hint={hint}>{children}</ItemBody>
    </DM.Item>
  );
});

export const MenuRadioItem = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof DM.RadioItem> & ItemExtras>(function MenuRadioItem(
  { icon, hint, shortcut, children, className, ...rest },
  ref,
) {
  return (
    <DM.RadioItem ref={ref} className={["bui-menu__item", className].filter(Boolean).join(" ")} data-kind="option" {...useClosingRow(rest)}>
      <ItemBody icon={icon} hint={hint} shortcut={shortcut} check>{children}</ItemBody>
    </DM.RadioItem>
  );
});

export const MenuCheckboxItem = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof DM.CheckboxItem> & ItemExtras>(function MenuCheckboxItem(
  { icon, hint, shortcut, children, className, ...rest },
  ref,
) {
  return (
    <DM.CheckboxItem ref={ref} className={["bui-menu__item", className].filter(Boolean).join(" ")} data-kind="option" {...useClosingRow(rest)}>
      <ItemBody icon={icon} hint={hint} shortcut={shortcut} check>{children}</ItemBody>
    </DM.CheckboxItem>
  );
});

export const MenuSubTrigger = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof DM.SubTrigger> & ItemExtras>(function MenuSubTrigger(
  { icon, children, className, ...rest },
  ref,
) {
  return (
    <DM.SubTrigger ref={ref} className={["bui-menu__item", className].filter(Boolean).join(" ")} {...useClosingRow(rest)}>
      <ItemBody icon={icon} hint={<IconChevronRight size="var(--ui-size-14)" />}>{children}</ItemBody>
    </DM.SubTrigger>
  );
});

/** A child menu 4 px from its parent, its first row level with the parent row (through its inset and edge). */
const SUB_ALIGN = -(menuMetrics.inset + 1);

export const MenuSubContent = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof DM.SubContent> & ContentExtras>(function MenuSubContent(
  { className, header, rows, children, collisionPadding = overlayMetrics.edge, ...rest },
  ref,
) {
  // Radix closes a submenu in an effect after its root: it plays its pop-out with the root, as inert.
  const inert = useContext(ClosedAt)?.open === false || undefined;
  const surface = useEscapeEndsFade(inert, ref);
  return (
    <DM.Portal>
      <DM.SubContent ref={surface} inert={inert} aria-hidden={inert} className={["bui-menu", className].filter(Boolean).join(" ")} sideOffset={overlayMetrics.menu} alignOffset={SUB_ALIGN} collisionPadding={collisionPadding} {...rest} {...closingLabels(inert)}>
        {header}
        <MenuList rows={rows}>{children}</MenuList>
      </DM.SubContent>
    </DM.Portal>
  );
});

export const MenuSeparator = () => <DM.Separator className="bui-menu__sep" />;
export const MenuLabel = ({ children }: { children: ReactNode }) => <DM.Label className="bui-menu__label">{children}</DM.Label>;

/* ---------- Context menu ---------- */
export function ContextMenu({ open, onOpenChange, ...rest }: ComponentPropsWithoutRef<typeof CM.Root>) {
  const noted = useNotedOpen(open, undefined, onOpenChange);
  return (
    <ClosedAt.Provider value={noted.value}>
      <CM.Root {...rest} open={noted.open} onOpenChange={noted.onOpenChange} />
    </ClosedAt.Provider>
  );
}
export const ContextMenuTrigger = CM.Trigger;

export const ContextMenuContent = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof CM.Content> & ContentExtras>(function ContextMenuContent(
  { className, collisionPadding = overlayMetrics.edge, onCloseAutoFocus, header, rows, children, ...rest },
  ref,
) {
  const guard = useCloseAutoFocusGuard(ref, onCloseAutoFocus);
  const surface = useEscapeEndsFade(guard.inert, guard.ref);
  return (
    <CM.Portal>
      <CM.Content ref={surface} inert={guard.inert} aria-hidden={guard.inert} className={["bui-menu", className].filter(Boolean).join(" ")} collisionPadding={collisionPadding} onCloseAutoFocus={guard.onCloseAutoFocus} {...rest} {...closingLabels(guard.inert)}>
        {header}
        <MenuList rows={rows}>{children}</MenuList>
      </CM.Content>
    </CM.Portal>
  );
});

export const ContextMenuItem = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof CM.Item> & ItemExtras>(function ContextMenuItem(
  { icon, shortcut, hint, tone, children, className, ...rest },
  ref,
) {
  return (
    <CM.Item ref={ref} className={["bui-menu__item", className].filter(Boolean).join(" ")} data-tone={tone} {...useClosingRow(rest)}>
      <ItemBody icon={icon} shortcut={shortcut} hint={hint}>{children}</ItemBody>
    </CM.Item>
  );
});

export const ContextMenuSeparator = () => <CM.Separator className="bui-menu__sep" />;
