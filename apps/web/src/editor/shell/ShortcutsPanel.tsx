import { IconButton, Kbd, Tabs, TabsContent, TabsList, TabsTrigger } from "@vangogh/ui";
import { useNavigate } from "../../navigation";
import { IconClose, IconPreferences } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef } from "react";
import { create } from "zustand";
import { CHORDS, SHORTCUTS } from "../../lib/shortcuts";

/*
 * Figma's keyboard shortcuts panel (Help ▸ Keyboard shortcuts, ⌃⇧?; UF2.26 P44): docked along the
 * bottom of the editor, one tab per group, every shortcut with its effective keys. The canvas stays
 * usable above it. Changing shortcuts stays in Settings ▸ Keyboard.
 */

interface ShortcutsPanelState {
  open: boolean;
  tab: string;
  toggle: () => void;
  close: () => void;
  setTab: (tab: string) => void;
}

export const useShortcutsPanel = create<ShortcutsPanelState>()((set) => ({
  open: false,
  tab: SHORTCUTS[0]!.group,
  toggle: () => set((s) => ({ open: !s.open })),
  close: () => set({ open: false }),
  setTab: (tab) => set({ tab }),
}));

const SHORTCUTS_PANEL_CHORD = CHORDS.shortcutsPanel;

export function ShortcutsPanel() {
  const { open, tab, setTab, close } = useShortcutsPanel();
  const navigate = useNavigate();
  const ref = useRef<HTMLElement>(null);
  const groups = useMemo(() => {
    const by = new Map<string, typeof SHORTCUTS>();
    for (const s of SHORTCUTS) by.set(s.group, [...(by.get(s.group) ?? []), s]);
    return [...by];
  }, []);

  // Opening moves focus into the panel (keyboard users land on the tabs); closing gives it back.
  useEffect(() => {
    if (!open) return;
    const before = document.activeElement as HTMLElement | null;
    ref.current?.querySelector<HTMLElement>('[role="tab"][data-state="active"]')?.focus({ preventScroll: true });
    return () => {
      if (before?.isConnected) before.focus({ preventScroll: true });
    };
  }, [open]);

  if (!open) return null;
  return (
    <section
      ref={ref}
      className="kbd-panel"
      aria-label="Keyboard shortcuts"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          e.preventDefault();
          close();
        }
      }}
    >
      <Tabs value={tab} onValueChange={setTab} className="kbd-panel__tabs">
        <div className="kbd-panel__head">
          <TabsList aria-label="Shortcut groups" className="kbd-panel__list">
            {groups.map(([g]) => (
              <TabsTrigger key={g} value={g}>
                {g}
              </TabsTrigger>
            ))}
          </TabsList>
          <IconButton
            label="Customize shortcuts"
            icon={<IconPreferences />}
            size="sm"
            onClick={() => {
              close();
              void navigate({ to: "/settings/$section", params: { section: "keyboard" } });
            }}
          />
          <IconButton label="Close" shortcut={SHORTCUTS_PANEL_CHORD} icon={<IconClose />} size="sm" onClick={close} />
        </div>
        {groups.map(([g, items]) => (
          <TabsContent key={g} value={g} className="kbd-panel__body">
            <ul className="kbd-panel__grid">
              {items.map((s) => (
                <li key={s.label} className="kbd-panel__item">
                  <span className="kbd-panel__label u-truncate" title={s.label}>{s.label}</span>
                  <Kbd shortcut={s.keys} boxed />
                </li>
              ))}
            </ul>
          </TabsContent>
        ))}
      </Tabs>
    </section>
  );
}
