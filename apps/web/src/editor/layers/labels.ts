import type { NodeKind } from "@vangogh/engine";

/** Human names for layer kinds (panel headers, popovers). */
export const KIND_LABEL: Record<NodeKind, string> = {
  document: "Document",
  page: "Page",
  frame: "Frame",
  group: "Group",
  rectangle: "Rectangle",
  ellipse: "Ellipse",
  text: "Text",
  line: "Line",
  polygon: "Polygon",
  star: "Star",
  vector: "Vector",
  booleanOp: "Boolean group",
  section: "Section",
  slice: "Slice",
  definitions: "Definitions",
  variableCollection: "Variable collection",
  variable: "Variable",
  style: "Style",
  component: "Component",
  componentSet: "Component set",
  instance: "Instance",
};

export const FONT_WEIGHTS = [
  { value: "300", label: "Light" },
  { value: "400", label: "Regular" },
  { value: "500", label: "Medium" },
  { value: "600", label: "Semibold" },
  { value: "700", label: "Bold" },
  { value: "800", label: "Extra bold" },
];

/** The weight options, plus the current value when it isn't one of them (e.g. 650). */
export function weightOptions(current: string | null): { value: string; label: string }[] {
  return current && !FONT_WEIGHTS.some((w) => w.value === current) ? [...FONT_WEIGHTS, { value: current, label: current }] : FONT_WEIGHTS;
}
