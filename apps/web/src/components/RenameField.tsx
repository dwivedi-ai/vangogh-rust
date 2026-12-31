import { afterMenuClose } from "@vangogh/ui";
import { useEffect, useRef, useState } from "react";

interface RenameFieldProps {
  value: string;
  onCommit: (next: string) => void;
  onCancel: () => void;
  ariaLabel: string;
  className?: string;
  /** Tab / ⇧Tab: commit, then go on to rename the next / previous item (Figma's layers). */
  onTab?: (back: boolean) => void;
}

/**
 * For a menu with a Rename item that opens a RenameField. Radix runs an item's `onSelect` before it
 * closes the menu, while the open menu still traps focus: a field opened right there loses focus at
 * once. So the rename `begin`s as soon as the menu has closed (`afterMenuClose`), in the same event,
 * so keys typed straight after the click land in the field; not when the menu's content unmounts
 * after its pop-out, which left them going nowhere. The menu gives focus back to its trigger only if
 * focus was lost with it, so it leaves the field alone; `onCloseAutoFocus` also says so explicitly.
 * Call `select` from the item's `onSelect` and pass `onCloseAutoFocus` to the menu's content (other
 * items still return focus to the trigger).
 */
export function useMenuRename(begin: () => void): { select: () => void; onCloseAutoFocus: (e: Event) => void } {
  const requested = useRef(false);
  return {
    select: () => {
      requested.current = true;
      afterMenuClose(begin);
    },
    onCloseAutoFocus: (e) => {
      if (!requested.current) return;
      requested.current = false;
      e.preventDefault();
    },
  };
}

/** Inline rename: Enter/blur commits, Esc cancels, empty or unchanged is a no-op. */
export function RenameField({ value, onCommit, onCancel, ariaLabel, className, onTab }: RenameFieldProps) {
  const [draft, setDraft] = useState(value);
  const ref = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useEffect(() => {
    ref.current?.focus();
    ref.current?.select();
  }, []);
  const finish = (commit: boolean) => {
    if (done.current) return;
    done.current = true;
    const next = draft.trim();
    if (commit && next && next !== value) onCommit(next);
    else onCancel();
  };
  return (
    <input
      ref={ref}
      className={["rename-field", className].filter(Boolean).join(" ")}
      aria-label={ariaLabel}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => finish(true)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(true);
        if (e.key === "Escape") finish(false);
        if (e.key === "Tab" && onTab) {
          e.preventDefault();
          finish(true);
          onTab(e.shiftKey);
        }
      }}
      onClick={(e) => e.stopPropagation()}
    />
  );
}
