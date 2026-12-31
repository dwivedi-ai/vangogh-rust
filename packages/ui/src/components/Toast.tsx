import { IconAlert, IconClose, IconInfo, IconSuccess, IconWarning } from "../icons";
import { useSyncExternalStore, type ReactNode } from "react";
import { IconButton } from "./IconButton";

type ToastTone = "info" | "success" | "warning" | "danger";

interface ToastInput {
  title: string;
  description?: ReactNode;
  tone?: ToastTone;
  action?: { label: string; onClick: () => void };
  /** A glyph naming the outcome (Trash, Download…); the tone's glyph otherwise. */
  icon?: ReactNode;
  /** ms; 0 keeps it until dismissed. */
  duration?: number;
}

interface ToastItem extends ToastInput {
  id: number;
}

let items: ToastItem[] = [];
let seq = 0;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

function dismissToast(id: number) {
  items = items.filter((t) => t.id !== id);
  emit();
}

export function toast(input: ToastInput): number {
  const id = ++seq;
  items = [...items.slice(-3), { ...input, id }];
  emit();
  const duration = input.duration ?? (input.tone === "danger" ? 6000 : 3500);
  if (duration > 0) setTimeout(() => dismissToast(id), duration);
  return id;
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};
const snapshot = () => items;

const ICONS: Record<ToastTone, ReactNode> = {
  info: <IconInfo />,
  success: <IconSuccess />,
  warning: <IconWarning />,
  danger: <IconAlert />,
};

/**
 * Q-04 885:1: one 400 px floating surface per outcome. A 20 px glyph in the tone's colour, the outcome at 600 and
 * an optional detail at 500 (4 apart), then the recovery action and the dismiss key, both 32 (44 on touch).
 */
export function Toaster() {
  const list = useSyncExternalStore(subscribe, snapshot, snapshot);
  return (
    <div className="bui-toaster" role="region" aria-label="Notifications" aria-live="polite">
      {list.map((t) => {
        const tone = t.tone ?? "info";
        return (
          <div key={t.id} className="bui-toast" data-tone={tone} data-detail={t.description ? true : undefined} role={tone === "danger" ? "alert" : "status"}>
            <span className="bui-toast__icon" aria-hidden="true">{t.icon ?? ICONS[tone]}</span>
            <div className="bui-toast__body">
              <span className="bui-toast__title">{t.title}</span>
              {t.description ? <span className="bui-toast__desc">{t.description}</span> : null}
            </div>
            {t.action ? (
              <button
                type="button"
                className="bui-btn bui-toast__action"
                data-variant="ghost"
                onClick={() => {
                  t.action?.onClick();
                  dismissToast(t.id);
                }}
              >
                {t.action.label}
              </button>
            ) : null}
            <IconButton className="bui-toast__dismiss" label="Dismiss" icon={<IconClose />} tooltip={false} onClick={() => dismissToast(t.id)} />
          </div>
        );
      })}
    </div>
  );
}
