import { useNavigate } from "../navigation";
import { Button, Dialog, DialogContent, Field, Select } from "@vangogh/ui";
import { IconImportFile } from "@vangogh/ui/icons";
import { useEffect, useRef, useState } from "react";
import { errorMessage, useImportFile, useProjects } from "../api/queries";
import { useApp } from "../state/app";

/** Import a `.vangogh` file into a project (docs/15 § Home: create a project, a file, or import). */
export function ImportDialog() {
  const state = useApp((s) => s.importFile);
  const close = useApp((s) => s.closeImport);
  const projects = useProjects();
  const importFile = useImportFile();
  const navigate = useNavigate();
  const input = useRef<HTMLInputElement>(null);
  // Only the person's choices are state, reset when the dialog opens: a refetch of the projects
  // while it's open must not drop the chosen file or project (the default follows the data).
  const [picked, setProjectId] = useState("");
  const [file, setFile] = useState<File | null>(null);
  const [error, setError] = useState<string | null>(null);
  const projectId = picked || state.projectId || projects.data?.[0]?.id || "";

  useEffect(() => {
    if (state.open) {
      setProjectId("");
      setFile(null);
      setError(null);
    }
  }, [state.open]);

  const submit = () => {
    if (!file || !projectId) return;
    importFile.mutate(
      { projectId, file },
      {
        onSuccess: (f) => {
          close();
          void navigate({ to: "/files/$fileId", params: { fileId: f.id } });
        },
        onError: (err) => setError(errorMessage(err)),
      },
    );
  };

  return (
    <Dialog open={state.open} onOpenChange={(o) => !o && close()}>
      <DialogContent
        title="Import file"
        icon={<IconImportFile />}
        footer={
          <>
            <Button variant="ghost" onClick={close}>
              Cancel
            </Button>
            <Button variant="primary" loading={importFile.isPending} disabled={!file || !projectId} onClick={submit}>
              Import
            </Button>
          </>
        }
      >
        <Field label="File" error={error}>
          <input
            ref={input}
            type="file"
            accept=".vangogh,application/json"
            hidden
            onChange={(e) => {
              setFile(e.target.files?.[0] ?? null);
              setError(null);
              e.target.value = "";
            }}
          />
          <button type="button" className="file-drop" data-filled={file ? true : undefined} onClick={() => input.current?.click()}>
            <IconImportFile aria-hidden="true" />
            <span className="u-truncate">{file ? file.name : "Choose a .vangogh file…"}</span>
            {file ? <span className="file-drop__size u-num">{file.size < 1024 * 1024 ? `${Math.ceil(file.size / 1024)} KB` : `${(file.size / 1024 / 1024).toFixed(1)} MB`}</span> : null}
          </button>
        </Field>
        <Field label="Project">
          <Select ariaLabel="Project" value={projectId} options={(projects.data ?? []).map((p) => ({ value: p.id, label: p.name }))} onChange={setProjectId} />
        </Field>
      </DialogContent>
    </Dialog>
  );
}
