import type { BooleanOperation } from "@vangogh/engine";
import { IconExclude, IconIntersect, IconSubtract, IconUnite } from "@vangogh/ui/icons";
import type { ReactNode } from "react";
import { CHORDS } from "../../lib/shortcuts";

/*
 * Boolean groups (P3.2) in the UI: the four operations with Figma's names, icons and shortcuts.
 */

interface BooleanOpInfo {
  op: BooleanOperation;
  label: string;
  icon: ReactNode;
  shortcut: string;
}

export const BOOLEAN_OPS: BooleanOpInfo[] = [
  { op: "union", label: "Union", icon: <IconUnite />, shortcut: CHORDS.union },
  { op: "subtract", label: "Subtract", icon: <IconSubtract />, shortcut: CHORDS.subtract },
  { op: "intersect", label: "Intersect", icon: <IconIntersect />, shortcut: CHORDS.intersect },
  { op: "exclude", label: "Exclude", icon: <IconExclude />, shortcut: CHORDS.exclude },
];

export const booleanIcon = (op: BooleanOperation | undefined) => BOOLEAN_OPS.find((b) => b.op === (op ?? "union"))!.icon;
