import { IconArrowUpRight, IconCode, IconComment, IconCompanion, IconCut, IconEllipse, IconEyedropper, IconFrame, IconImage, IconInteract, IconLine, IconMeasure, IconMore, IconMove, IconMoveFilled, IconPan, IconPen, IconPencil, IconPolygon, IconPreferences, IconRectangle, IconScale, IconSection, IconSelectElements, IconStar, IconText, IconVisualEdits } from "@vangogh/ui/icons";
import type { ReactNode } from "react";

const TOOL_IDS = [
  "move", "select-elements", "visual-edits", "interact", "hand",
  "frame", "section", "slice",
  "rect", "line", "arrow", "ellipse", "polygon", "star", "image",
  "pen", "pencil", "text", "comment", "ask-ai",
  "scale", "eyedropper", "measure", "dev-mode", "toolbar-settings",
] as const;

export type ToolId = (typeof TOOL_IDS)[number];

interface ToolDef {
  id: ToolId;
  label: string;
  /** Short description for tooltips/menus. */
  hint?: string;
  shortcut?: string;
  /** More keys that pick it (Figma: A and F are both the Frame tool). */
  aliases?: string[];
  icon: ReactNode;
  /** "tool" = becomes the active tool; "action" = fires once. */
  kind: "tool" | "action";
}

const t = (id: ToolId, label: string, icon: ReactNode, shortcut?: string, kind: ToolDef["kind"] = "tool", hint?: string): ToolDef => ({ id, label, icon, shortcut, kind, hint });

export const TOOLS: Record<ToolId, ToolDef> = {
  move: t("move", "Move", <IconMove />, "V"),
  "select-elements": t("select-elements", "Select elements", <IconSelectElements />, "S", "tool", "Pick any element to comment, ask AI, or add to a session"),
  "visual-edits": t("visual-edits", "Visual edits", <IconVisualEdits />, "E", "tool", "Edit text, colors and spacing directly on the canvas"),
  interact: t("interact", "Interact", <IconInteract />, "U", "tool", "Use the live app on a captured screen: click, type and scroll"),
  hand: t("hand", "Hand", <IconPan />, "H"),
  frame: { ...t("frame", "Frame", <IconFrame />, "F"), aliases: ["A"] },
  section: t("section", "Section", <IconSection />, "Shift+S"),
  slice: t("slice", "Slice", <IconCut />),
  rect: t("rect", "Rectangle", <IconRectangle />, "R"),
  line: t("line", "Line", <IconLine />, "L"),
  arrow: t("arrow", "Arrow", <IconArrowUpRight />, "Shift+L"),
  ellipse: t("ellipse", "Ellipse", <IconEllipse />, "O"),
  polygon: t("polygon", "Polygon", <IconPolygon />),
  star: t("star", "Star", <IconStar />),
  image: t("image", "Place image", <IconImage />, "Mod+Shift+K", "action"),
  pen: t("pen", "Pen", <IconPen />, "P"),
  pencil: t("pencil", "Pencil", <IconPencil />, "Shift+P"),
  text: t("text", "Text", <IconText />, "T"),
  comment: t("comment", "Comment", <IconComment />, "C"),
  "ask-ai": t("ask-ai", "Ask AI", <IconCompanion />, "Mod+Enter", "action", "Prompt about the current selection"),
  scale: t("scale", "Scale", <IconScale />, "K"),
  eyedropper: t("eyedropper", "Eyedropper", <IconEyedropper />, "I"),
  measure: t("measure", "Measure", <IconMeasure />),
  "dev-mode": t("dev-mode", "Dev mode", <IconCode />, "Shift+D", "action"),
  "toolbar-settings": t("toolbar-settings", "Toolbar settings…", <IconPreferences />, undefined, "action"),
};

/** A tool's glyph in the dock: the active Move tool takes the filled pointer (I-01 §3). */
export const toolIcon = (id: ToolId, active: boolean): ReactNode => (id === "move" && active ? <IconMoveFilled /> : TOOLS[id].icon);

export const MORE_ICON = <IconMore />;

export const isToolId = (v: unknown): v is ToolId => typeof v === "string" && (TOOL_IDS as readonly string[]).includes(v);
