import * as RD from "@radix-ui/react-dialog";
import { IconClose } from "../icons";
import type { ReactNode } from "react";
import { givingFocusBack } from "./focusReturn";
import { IconButton } from "./IconButton";

export const Dialog = RD.Root;

/**
 * A dialog with no header or padding of its own (the command palette): the overlay, focus trap
 * and Esc handling of `Dialog`, around the caller's layout. `title`/`description` are for screen readers.
 */
export function DialogPanel({
  title,
  description,
  className,
  overlayClassName,
  onOpenAutoFocus,
  children,
}: {
  title: string;
  description?: string;
  className?: string;
  overlayClassName?: string;
  onOpenAutoFocus?: (e: Event) => void;
  children: ReactNode;
}) {
  return (
    <RD.Portal>
      <RD.Overlay className={["bui-overlay", overlayClassName].filter(Boolean).join(" ")} />
      <RD.Content className={className} aria-label={title} onOpenAutoFocus={onOpenAutoFocus} onCloseAutoFocus={givingFocusBack}>
        <RD.Title className="u-sr-only">{title}</RD.Title>
        <RD.Description className="u-sr-only">{description ?? title}</RD.Description>
        {children}
      </RD.Content>
    </RD.Portal>
  );
}

export interface DialogContentProps {
  title: string;
  description?: ReactNode;
  /** An optional 20 px glyph before the title (Q-04 863:1); `iconTone` colours it by meaning. */
  icon?: ReactNode;
  iconTone?: "review" | "ai" | "danger" | "success";
  children?: ReactNode;
  footer?: ReactNode;
  /** Q-04 §6 widths: small 440, medium 480 (the default), large 520, wide 620. */
  width?: "small" | "medium" | "large" | "wide";
  className?: string;
  onOpenAutoFocus?: (e: Event) => void;
}

/**
 * One dialog template (Q-04 §6): a pinned header (icon, title, close) and description, a body that alone
 * scrolls when the window is short, and a pinned footer of 32 px actions.
 */
export function DialogContent({ title, description, icon, iconTone, children, footer, width, className, onOpenAutoFocus }: DialogContentProps) {
  // Q-04 §9: a control marked `data-autofocus` (the safe choice, or a field other than the first), else the first
  // field in the body, else the title — never the close key, and never a grant.
  const openFocus = (e: Event) => {
    onOpenAutoFocus?.(e);
    if (e.defaultPrevented) return;
    const root = e.currentTarget as HTMLElement | null;
    if (!root) return;
    const target = root.querySelector<HTMLElement>("[data-autofocus]:not(:disabled)")
      ?? root.querySelector<HTMLElement>(".bui-dialog__body :is(input:not([type=hidden], [type=checkbox], [type=radio], [type=file]), textarea, [contenteditable=true]):not(:disabled, [readonly])")
      ?? root.querySelector<HTMLElement>(".bui-dialog__title");
    if (!target) return;
    e.preventDefault();
    if (target.classList.contains("bui-dialog__title")) target.tabIndex = -1;
    target.focus({ preventScroll: true });
  };
  return (
    <RD.Portal>
      <RD.Overlay className="bui-overlay" />
      <RD.Content className={["bui-dialog", className].filter(Boolean).join(" ")} data-width={width} onOpenAutoFocus={openFocus} onCloseAutoFocus={givingFocusBack}>
        <div className="bui-dialog__head">
          {icon ? <span className="bui-dialog__icon" data-tone={iconTone} aria-hidden="true">{icon}</span> : null}
          <RD.Title className="bui-dialog__title">{title}</RD.Title>
          <RD.Close asChild>
            <IconButton className="bui-dialog__close" label="Close" icon={<IconClose />} tooltip={false} />
          </RD.Close>
        </div>
        {description ? <RD.Description className="bui-dialog__desc">{description}</RD.Description> : <RD.Description className="u-sr-only">{title}</RD.Description>}
        {children ? <div className="bui-dialog__body">{children}</div> : null}
        {footer ? <div className="bui-dialog__foot">{footer}</div> : null}
      </RD.Content>
    </RD.Portal>
  );
}
