const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);

const ARROWS: Record<string, string> = { ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" };
const MAC: Record<string, string> = { Mod: "⌘", Cmd: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧", Enter: "↵", Backspace: "⌫", Esc: "Esc", ...ARROWS };
const OTHER: Record<string, string> = { Mod: "Ctrl", Cmd: "Ctrl", Ctrl: "Ctrl", Alt: "Alt", Shift: "Shift", Enter: "↵", Backspace: "⌫", Esc: "Esc", ...ARROWS };

let remap: (shortcut: string) => string = (s) => s;

/** Let the app map default shortcuts to customized ones (keyboard customization); Kbd shows the result. */
export function setShortcutRemap(fn: (shortcut: string) => string): void {
  remap = fn;
}

/** macOS writes modifiers in a fixed order: ⌃⌥⇧⌘ (⇧⌘Z, ⌥⌘], ⌃⌘M — as Figma's menus do). */
const MAC_ORDER = ["Ctrl", "Alt", "Shift", "Mod", "Cmd"];

/** Split a shortcut like "Mod+Shift+\\" into display keys for the current platform. */
export function formatShortcut(shortcut: string, mac = isMac): string[] {
  const map = mac ? MAC : OTHER;
  let parts = shortcut.split("+").filter(Boolean);
  if (mac) {
    const mods = parts.filter((p, i) => i < parts.length - 1 && MAC_ORDER.includes(p));
    const rest = parts.filter((p, i) => !(i < parts.length - 1 && MAC_ORDER.includes(p)));
    parts = [...mods.sort((a, b) => MAC_ORDER.indexOf(a) - MAC_ORDER.indexOf(b)), ...rest];
  }
  return parts.map((k) => map[k] ?? (k.length === 1 ? k.toUpperCase() : k));
}

/** A shortcut as plain text for prose (toasts, tooltips): "⌥⌘V" on macOS, "Ctrl+Alt+V" elsewhere. */
export function shortcutLabel(shortcut: string, mac = isMac): string {
  return formatShortcut(shortcut, mac).join(mac ? "" : "+");
}

export interface KbdProps {
  shortcut: string;
  boxed?: boolean;
  className?: string;
  /** A key that isn't a customizable hotkey (the composer's Enter, a gesture): never remapped. */
  fixed?: boolean;
}

export function Kbd({ shortcut: raw, boxed, className, fixed }: KbdProps) {
  const shortcut = fixed ? raw : remap(raw);
  const keys = formatShortcut(shortcut);
  return (
    <span className={["bui-kbd", className].filter(Boolean).join(" ")} data-boxed={boxed || undefined} aria-label={shortcut.replace(/\+/g, " ")}>
      {keys.map((k, i) => (
        <kbd key={i}>{k}</kbd>
      ))}
    </span>
  );
}
