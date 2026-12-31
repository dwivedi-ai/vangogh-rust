import { create } from "zustand";
import { Button, Dialog, DialogContent } from "@vangogh/ui";
import type { ReactNode } from "react";

export interface ConfirmOptions {
  title: string;
  description: ReactNode;
  confirmLabel: string;
  tone?: "danger" | "primary";
}

/** Consequence first; the safe choice has focus, so Enter never confirms a destructive action (Q-04 863:141). */
export interface ConfirmDialogProps extends ConfirmOptions {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onConfirm: () => void;
}

export function ConfirmDialog({ open, onOpenChange, title, description, confirmLabel, tone = "danger", onConfirm }: ConfirmDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        title={title}
        description={description}
        width="small"
        footer={
          <>
            <Button variant="secondary" autoFocus data-autofocus onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button
              variant={tone}
              onClick={() => {
                onConfirm();
                onOpenChange(false);
              }}
            >
              {confirmLabel}
            </Button>
          </>
        }
      />
    </Dialog>
  );
}

/*
 * `await confirmAction({...})` → true/false, from anywhere (not just components). One dialog,
 * mounted once in the root route.
 */

interface ConfirmState {
  current: (ConfirmOptions & { resolve: (ok: boolean) => void }) | null;
}

const useConfirm = create<ConfirmState>()(() => ({ current: null }));

export function confirmAction(opts: ConfirmOptions, signal?: AbortSignal): Promise<boolean> {
  if (signal?.aborted) return Promise.resolve(false);
  useConfirm.getState().current?.resolve(false);
  return new Promise((resolve) => {
    const cancel = () => {
      useConfirm.setState({ current: null });
      resolve(false);
    };
    signal?.addEventListener("abort", cancel, { once: true });
    useConfirm.setState({ current: { ...opts, resolve: (ok) => {
      signal?.removeEventListener("abort", cancel);
      resolve(ok);
    } } });
  });
}

export function GlobalConfirm() {
  const current = useConfirm((s) => s.current);
  const finish = (ok: boolean) => {
    current?.resolve(ok);
    useConfirm.setState({ current: null });
  };
  return (
    <ConfirmDialog
      open={!!current}
      onOpenChange={(open) => !open && finish(false)}
      title={current?.title ?? ""}
      description={current?.description ?? ""}
      confirmLabel={current?.confirmLabel ?? "OK"}
      tone={current?.tone ?? "danger"}
      onConfirm={() => finish(true)}
    />
  );
}
