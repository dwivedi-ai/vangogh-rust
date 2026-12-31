import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import type { ControlSize } from "./Button";
import { Tooltip } from "./Tooltip";

export interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
  /** Accessible label, also shown as the tooltip. */
  label: string;
  icon: ReactNode;
  size?: ControlSize;
  active?: boolean;
  shortcut?: string;
  /** The shortcut isn't a customizable hotkey (the tooltip shows it as is). */
  shortcutFixed?: boolean;
  /** Set false to suppress the tooltip (e.g. inside menus). */
  tooltip?: boolean;
  tooltipSide?: "top" | "right" | "bottom" | "left";
}

export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(function IconButton(
  { label, icon, size = "md", active, shortcut, shortcutFixed, tooltip = true, tooltipSide, className, type = "button", ...rest },
  ref,
) {
  // Toggle state: aria-pressed, unless a role brings its own (radio → aria-checked, tab → aria-selected).
  const ownState = rest.role === "radio" || rest.role === "menuitemradio" || rest.role === "tab" || rest.role === "switch";
  const button = (
    <button
      ref={ref}
      type={type}
      aria-label={label}
      aria-pressed={active === undefined || ownState ? undefined : active}
      className={["bui-iconbtn", className].filter(Boolean).join(" ")}
      data-size={size}
      data-active={active || undefined}
      {...rest}
    >
      {icon}
    </button>
  );
  if (!tooltip) return button;
  return (
    <Tooltip content={label} shortcut={shortcut} shortcutFixed={shortcutFixed} side={tooltipSide}>
      {button}
    </Tooltip>
  );
});
