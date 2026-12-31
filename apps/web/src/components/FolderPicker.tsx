import { Button, Dialog, DialogContent, Field, Input } from "@vangogh/ui";
import { IconOpenFolder } from "@vangogh/ui/icons";
import { useId, useState } from "react";
import { errorMessage, useDirListing } from "../api/queries";
import { FolderBrowser } from "./FolderBrowser";

interface FolderPickerProps {
  initialPath?: string;
  title: string;
  description: string;
  label: string;
  confirmLabel: string;
  onSubmit(path: string): Promise<unknown>;
  close(): void;
}

/** Browsing never submits a path. A failed operation keeps the exact input
 * visible, including when the destination directory doesn't exist yet. */
export function FolderPicker({ initialPath, title, description, label, confirmLabel, onSubmit, close }: FolderPickerProps) {
  const id = useId();
  const [browse, setBrowse] = useState(initialPath);
  const [input, setInput] = useState(initialPath);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string>();
  const listing = useDirListing(browse, true);
  const path = input ?? listing.data?.path ?? "";
  const error = failure ?? (listing.error && (!input || path === browse) ? errorMessage(listing.error) : null);
  const edit = (next: string) => {
    setInput(next);
    setFailure(undefined);
  };
  const go = (next: string) => {
    if (busy) return;
    setBrowse(next);
    edit(next);
  };
  const submit = async () => {
    if (busy || !path.trim()) return;
    setBusy(true);
    setFailure(undefined);
    try {
      await onSubmit(path.trim());
      close();
    } catch (err) {
      setFailure(errorMessage(err));
      setBusy(false);
    }
  };
  return (
    <Dialog open onOpenChange={(open) => { if (!open && !busy) close(); }}>
      <DialogContent title={title} icon={<IconOpenFolder />} width="wide" description={description} footer={<>
        <Button variant="ghost" disabled={busy} onClick={close}>Cancel</Button>
        <Button variant="primary" disabled={!path.trim()} loading={busy} onClick={() => void submit()}>{confirmLabel}</Button>
      </>}>
        <Field label={label} htmlFor={id} error={error}>
          <Input id={id} autoFocus value={path} invalid={!!error} spellCheck={false} disabled={busy}
            onChange={(e) => edit(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && path.trim()) go(path.trim()); }} />
        </Field>
        <FolderBrowser listing={listing.data} pending={listing.isPending} fetching={listing.isFetching} onGo={go} />
      </DialogContent>
    </Dialog>
  );
}
