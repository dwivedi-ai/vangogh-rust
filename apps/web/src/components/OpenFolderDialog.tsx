import { useNavigate } from "../navigation";
import { Button, Dialog, DialogContent, Field, Input } from "@vangogh/ui";
import { IconFolder, IconOpenFolder, IconWarning } from "@vangogh/ui/icons";
import { useEffect, useRef, useState } from "react";
import { ApiError } from "../api";
import { errorMessage, useDirListing, useOpenFolder } from "../api/queries";
import { confirmAction } from "./ConfirmDialog";
import { FolderBrowser } from "./FolderBrowser";
import { plural } from "../lib/text";
import { useApp } from "../state/app";

/**
 * "Open folder…" (docs/15 § Home: create a project from a new folder or an existing one). The
 * browser can't see local paths, so the local server lists folders; typing a path works too.
 * Folders outside the workspace are linked in place, never moved.
 */
export function OpenFolderDialog() {
  const open = useApp((s) => s.openFolderOpen);
  const setOpen = useApp((s) => s.setOpenFolderOpen);
  const navigate = useNavigate();
  const openFolder = useOpenFolder();
  // `browse` is the folder being listed; `path` is the text field (follows browsing, editable).
  const [browse, setBrowse] = useState<string | undefined>(undefined);
  const [path, setPath] = useState("");
  const typed = useRef(false);
  const [error, setError] = useState<string | null>(null);
  // The folder the server found to be a codebase (409 `looks_like_codebase`): offer Lens instead.
  const [codebase, setCodebase] = useState<string | null>(null);
  const listing = useDirListing(browse, open);

  useEffect(() => {
    if (open) {
      typed.current = false;
      setBrowse(undefined);
      setPath("");
      setError(null);
      setCodebase(null);
    }
  }, [open]);
  useEffect(() => {
    // The field follows browsing, but a listing that arrives after the person typed doesn't overwrite it.
    if (listing.data && !typed.current) setPath(listing.data.path);
  }, [listing.data]);

  const go = (to: string) => {
    setError(null);
    setCodebase(null);
    typed.current = false;
    setBrowse(to);
  };
  const openAsCodebase = (folder: string) => {
    setOpen(false);
    useApp.getState().openCodebase({ path: folder });
  };
  /** Open the folder; `asFolder`: as a vanGogh folder although it looks like a codebase (the person chose that). */
  const submit = (asFolder = false, relink?: string): void => {
    const target = asFolder && codebase ? codebase : path.trim();
    if (!target) return setError("Choose a folder.");
    openFolder.mutate({ path: target, asFolder, ...(relink && { relink }) }, {
      onSuccess: (p) => {
        setOpen(false);
        void navigate({ to: "/projects/$projectId", params: { projectId: p.id } });
      },
      onError: async (err) => {
        if (!relink && err instanceof ApiError && err.code === "moved_project" && typeof err.data.relink === "string") {
          if (await confirmAction({ title: "Use moved project folder?", description: err.message, confirmLabel: "Use moved folder", tone: "primary" })) {
            submit(false, err.data.relink);
          }
          return;
        }
        // The server names the folder it read (the error object's `path`).
        if (err instanceof ApiError && err.code === "looks_like_codebase") setCodebase(typeof err.data.path === "string" ? err.data.path : target);
        else setError(errorMessage(err));
      },
    });
  };

  const d = listing.data;
  const summary = !d
    ? null
    : d.isProject
      ? "This folder is a vanGogh project. It opens with its files, sessions and comments."
      : d.vangoghFiles
        ? `A new project will be created here with ${plural(d.vangoghFiles, ".vangogh file")} in it.`
        : "A new, empty project will be created in this folder.";

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent
        title="Open folder"
        icon={<IconOpenFolder />}
        description="Folders outside your workspace stay where they are."
        width="wide"
        footer={
          <>
            {codebase ? (
              <Button variant="secondary" className="dialog-foot-start" icon={<IconFolder />} loading={openFolder.isPending} onClick={() => submit(true)}>
                Use as vanGogh folder
              </Button>
            ) : null}
            <Button variant="ghost" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            {codebase ? (
              <>
                <Button variant="primary" disabled={openFolder.isPending} onClick={() => openAsCodebase(codebase)}>
                  Open as codebase
                </Button>
              </>
            ) : (
              <Button variant="primary" loading={openFolder.isPending} disabled={!path.trim()} onClick={() => submit()}>
                Open folder
              </Button>
            )}
          </>
        }
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            // Enter in the path field browses to that folder; the button opens it.
            if (path.trim() && path.trim() !== d?.path) go(path.trim());
            else if (codebase) openAsCodebase(codebase);
            else submit();
          }}
          style={{ display: "contents" }}
        >
          <Field label="Folder" htmlFor="of-path" error={error ?? (listing.isError ? errorMessage(listing.error) : null)}>
            <Input
              id="of-path"
              autoFocus
              placeholder="/home/you/Designs/My app"
              value={path}
              spellCheck={false}
              invalid={!!error || listing.isError}
              onChange={(e) => {
                typed.current = true;
                setPath(e.target.value);
                setError(null);
                setCodebase(null);
              }}
            />
          </Field>
          <FolderBrowser listing={d} pending={listing.isPending} fetching={listing.isFetching} onGo={go} />
          {codebase ? (
            <p className="dialog-note" data-tone="review" role="status">
              <IconWarning aria-hidden="true" />
              <span>This looks like a web project. Open it as code to capture its screens into a new file; the folder isn’t changed.</span>
            </p>
          ) : summary ? (
            <p className="folder-browser__summary">{summary}</p>
          ) : null}
          <button type="submit" hidden />
        </form>
      </DialogContent>
    </Dialog>
  );
}
