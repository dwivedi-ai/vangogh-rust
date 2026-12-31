import { Button, Dialog, DialogContent, Field, Input } from "@vangogh/ui";
import { useId, useState } from "react";
import { plural } from "../lib/text";

interface EmptyTrashDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  projects: number;
  files: number;
  onConfirm: () => void;
}

/** What emptying removes, by kind: "2 projects and 21 files". */
export function trashContents(projects: number, files: number): string {
  return [projects ? plural(projects, "project") : "", files ? plural(files, "file") : ""].filter(Boolean).join(" and ");
}

/**
 * Emptying the trash can't be undone, so it asks for the item count (Atelier 263:23). The safe
 * action has focus; the destructive one names the count and stays off until the count is typed.
 */
export function EmptyTrashDialog({ open, onOpenChange, projects, files, onConfirm }: EmptyTrashDialogProps) {
  const total = projects + files;
  const [typed, setTyped] = useState("");
  const id = useId();
  const ready = typed.trim() === String(total);
  const close = (next: boolean) => {
    if (!next) setTyped("");
    onOpenChange(next);
  };
  const confirm = () => {
    if (!ready) return;
    onConfirm();
    close(false);
  };

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent
        title={`Delete ${plural(total, "item")} forever?`}
        description={
          <>
            This permanently removes {trashContents(projects, files)} from disk. Type {total} to confirm.
          </>
        }
        width="small"
        footer={
          <>
            <Button variant="secondary" autoFocus data-autofocus onClick={() => close(false)}>
              Keep items
            </Button>
            <Button variant="danger" disabled={!ready} onClick={confirm}>
              Delete {plural(total, "item")} forever
            </Button>
          </>
        }
      >
        <Field label="Item count" htmlFor={id}>
          <Input
            id={id}
            inputMode="numeric"
            autoComplete="off"
            placeholder={`Enter ${total}`}
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                confirm();
              }
            }}
          />
        </Field>
      </DialogContent>
    </Dialog>
  );
}
