import type { Node } from "@vangogh/engine";
import { IconArrowUpRight, IconComponent, IconComponentSet, IconCut, IconDesktop, IconEllipse, IconFrame, IconGroup, IconImage, IconInstance, IconLine, IconMask, IconPath, IconPhone, IconPolygon, IconRectangle, IconSection, IconStar, IconTablet, IconText } from "@vangogh/ui/icons";
import type { ReactNode } from "react";
import { booleanIcon } from "./booleans";
import { displayDevice } from "../inspector/devices";
import { autoLayoutIcon } from "./layoutIcons";

/** A layer's icon in the Layers panel (also in the canvas menu's Select layer ▸). */
export function layerIcon(n: Node, isScreen: boolean): ReactNode {
  if (isScreen) {
    const d = displayDevice(n);
    return d === "phone" ? <IconPhone /> : d === "tablet" ? <IconTablet /> : d === "desktop" ? <IconDesktop /> : <IconFrame />;
  }
  if (n.mask) return <IconMask />;
  switch (n.kind) {
    case "frame":
      // Auto layout shows its flow, so a frame that places its children reads differently from a
      // plain one (Figma; UF1 G1).
      return n.autoLayout ? autoLayoutIcon(n.autoLayout) : <IconFrame />;
    case "group":
      return <IconGroup />;
    case "text":
      return <IconText />;
    case "ellipse":
      return <IconEllipse />;
    case "polygon":
      return <IconPolygon />;
    case "star":
      return <IconStar />;
    case "vector":
      return <IconPath />;
    case "component":
      return <IconComponent />;
    case "componentSet":
      return <IconComponentSet />;
    case "instance":
      return <IconInstance />;
    case "booleanOp":
      return booleanIcon(n.boolean?.op);
    case "section":
      return <IconSection />;
    case "slice":
      return <IconCut />;
    case "rectangle":
      // Figma shows pictures as images, not rectangles.
      return n.fills.some((p) => p.type === "image" && p.visible) ? <IconImage /> : <IconRectangle />;
    case "line":
      return n.line?.endCap === "arrow" || n.line?.startCap === "arrow" ? <IconArrowUpRight /> : <IconLine />;
    default:
      return <IconRectangle />;
  }
}
