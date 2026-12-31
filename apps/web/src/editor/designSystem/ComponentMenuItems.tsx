import type { Node } from "@vangogh/engine";
import { MenuItem, MenuSeparator } from "@vangogh/ui";
import { IconComponent, IconReset, IconSlot, IconToMain, IconUnlink, IconVariants } from "@vangogh/ui/icons";
import { useDoc } from "../doc/useFileSync";
import { enclosingMain } from "./properties";
import { CHORDS } from "../../lib/shortcuts";
import { addVariant, convertToSlot, createComponent, detachInstances, goToMain, mainOf, resetChanges, restoreComponent } from "./componentActions";

/**
 * The canvas menu's component items (Figma): Create component for plain layers; for an instance
 * Go to main component, Reset all changes and Detach instance (or Restore main component when its
 * main was deleted); for a layer inside an instance, Go to main component and its Reset.
 */
export function ComponentMenuItems({ nodes, readOnly }: { nodes: readonly Node[]; readOnly: boolean }) {
  const inMain = useDoc((s) => !!s.doc && nodes.length > 0 && nodes.every((n) => !n.instanceSource && n.kind !== "component" && !!enclosingMain(s.doc!, n.id)));
  if (!nodes.length) return null;
  const one = nodes.length === 1 ? nodes[0]! : null;
  const instances = nodes.filter((n) => n.kind === "instance");
  const inside = nodes.some((n) => n.instanceSource);
  const plain = !inMain && nodes.every((n) => n.kind !== "component" && n.kind !== "componentSet" && n.kind !== "instance" && !n.instanceSource && n.kind !== "slice");
  const items = [];
  if (plain)
    items.push(
      <MenuItem key="create" icon={<IconComponent />} shortcut={CHORDS.createComponent} disabled={readOnly} onSelect={() => void createComponent()}>
        Create component
      </MenuItem>,
    );
  if (one && (one.kind === "instance" || one.instanceSource)) {
    const main = mainOf(one.id);
    if (main)
      items.push(
        <MenuItem key="goto" icon={<IconToMain />} shortcut={CHORDS.goToMain} onSelect={() => goToMain(one.id)}>
          Go to main component
        </MenuItem>,
      );
    else if (one.kind === "instance" && !one.instanceSource)
      items.push(
        <MenuItem key="restore" icon={<IconToMain />} disabled={readOnly} onSelect={() => void restoreComponent(one.id)}>
          Restore main component
        </MenuItem>,
      );
  }
  if (instances.length || inside)
    items.push(
      <MenuItem key="reset" icon={<IconReset />} disabled={readOnly} onSelect={() => void resetChanges(nodes.map((n) => n.id))}>
        Reset all changes
      </MenuItem>,
    );
  if (instances.length)
    items.push(
      <MenuItem key="detach" icon={<IconUnlink />} shortcut={CHORDS.detachInstance} disabled={readOnly} onSelect={() => void detachInstances(instances.map((n) => n.id))}>
        Detach instance
      </MenuItem>,
    );
  if (one && (one.kind === "component" || one.kind === "componentSet") && !one.instanceSource)
    items.push(
      <MenuItem key="variant" icon={<IconVariants />} disabled={readOnly} onSelect={() => void addVariant(one.id)}>
        Add variant
      </MenuItem>,
    );
  if (inMain)
    items.push(
      <MenuItem key="slot" icon={<IconSlot />} shortcut={CHORDS.convertToSlot} disabled={readOnly} onSelect={() => void convertToSlot()}>
        {one?.kind === "frame" ? "Convert to slot" : "Wrap in new slot"}
      </MenuItem>,
    );
  if (!items.length) return null;
  return (
    <>
      <MenuSeparator />
      {items}
    </>
  );
}
