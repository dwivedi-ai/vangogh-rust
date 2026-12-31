import { IconComponent } from "@vangogh/ui/icons";
import type { NodeId, PreferredValue } from "@vangogh/engine";
import { useMemo } from "react";
import { useDoc } from "../doc/useFileSync";
import { NodeThumb } from "./NodeThumb";
import { PickerList, type PickerItem } from "./PickerList";
import { allMains, mainLabel } from "./properties";

/*
 * Figma's swap list ("Choose instance"): the file's main components, preferred ones first, grouped
 * by set or slash group, searchable, with the keyboard. The item under the pointer (or chosen
 * with ↑/↓) shows a bigger preview beside the list. Picking swaps at once (one undo step); Esc
 * closes without a change.
 */

export function SwapPicker({ title = "Swap instance", current, preferred = [], exclude, onPick, onClose }: { title?: string; current: NodeId | null; preferred?: readonly PreferredValue[]; exclude?: (id: NodeId) => boolean; onPick: (id: NodeId) => void; onClose: () => void }) {
  const version = useDoc((s) => s.version);
  const doc = useDoc((s) => s.doc);
  const items = useMemo(() => {
    if (!doc) return [];
    const prefer = new Set(preferred.map((p) => p.key));
    const mains = allMains(doc);
    const item = (m: (typeof mains)[number], section: string): PickerItem => {
      const { group, label } = mainLabel(doc, m);
      return {
        id: m.id,
        label,
        search: `${group} ${label}`,
        section,
        group,
        preview: <IconComponent />,
        title: [group ? `${group} / ${label}` : label, m.component?.description].filter(Boolean).join("\n"),
        disabled: exclude?.(m.id),
      };
    };
    const first = mains.filter((m) => prefer.has(m.id)).map((m) => item(m, "Preferred"));
    const rest = mains.filter((m) => !prefer.has(m.id)).map((m) => item(m, "Created in this file"));
    return [...first, ...rest];
  }, [doc, version, preferred, exclude]); // eslint-disable-line react-hooks/exhaustive-deps
  const preview = (id: NodeId) => {
    const m = doc?.get(id);
    if (!doc || !m) return null;
    const { group, label } = mainLabel(doc, m);
    return (
      <>
        <NodeThumb key={id} id={id} alt="" className="vpick__thumb" fallback={<IconComponent />} />
        <span className="vpick__preview-name u-truncate">{group ? `${group} / ${label}` : label}</span>
        {m.component?.description ? <span className="vpick__preview-desc">{m.component.description}</span> : null}
      </>
    );
  };
  return <PickerList title={title} items={items} current={current} empty="No main components in this file yet. ⌥⌘K makes one." onPick={onPick} onClose={onClose} hoverPreview={preview} />;
}
