import { Menu, MenuContent, MenuRadioGroup, MenuRadioItem, MenuTrigger } from "@vangogh/ui";
import { IconChevronDown } from "@vangogh/ui/icons";
import { useEffect, useRef, useState, type ReactNode } from "react";

export interface Section {
  id: string;
  label: string;
  /** The destination's 16 px object glyph (C-02 §4), on the trigger and on its row. */
  icon?: ReactNode;
}

/**
 * The current section as a trigger, on a narrow window (S-02b 576:296, S-13b 578:1): Enter, Space
 * or Down opens a complete list with the current section focused and checked; arrows move focus
 * without navigating; Enter chooses; Esc keeps the current section. Each destination carries its glyph
 * on the trigger and on its row (C-02 891:265).
 */
export function SectionMenu({ label, sections, current, onSelect, className }: {
  label: string; sections: readonly Section[]; current: string; onSelect: (id: string) => void; className?: string;
}) {
  const content = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const active = sections.find((s) => s.id === current) ?? sections[0];
  // Radix focuses the first item (or the list) as it opens; the current section takes focus after.
  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => content.current?.querySelector<HTMLElement>('[role="menuitemradio"][aria-checked="true"]')?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open]);
  return (
    <Menu open={open} onOpenChange={setOpen}>
      <MenuTrigger asChild>
        <button type="button" className={["section-menu", className].filter(Boolean).join(" ")} aria-label={`${label}: ${active?.label ?? ""}`}>
          {active?.icon ? <span className="section-menu__icon" aria-hidden="true">{active.icon}</span> : null}
          <span className="section-menu__label u-truncate">{active?.label}</span>
          <IconChevronDown aria-hidden="true" />
        </button>
      </MenuTrigger>
      <MenuContent
        ref={content}
        align="start"
        className="section-menu__list"
      >
        <MenuRadioGroup value={current} onValueChange={onSelect}>
          {sections.map((s) => (
            <MenuRadioItem key={s.id} value={s.id} icon={s.icon}>
              {s.label}
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
      </MenuContent>
    </Menu>
  );
}
