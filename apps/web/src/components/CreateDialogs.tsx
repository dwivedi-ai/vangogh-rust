import { useNavigate } from "../navigation";
import { Button, Dialog, DialogContent, Field, Input, Select } from "@vangogh/ui";
import { IconNewFile, IconNewFolder, IconOpenFolder } from "@vangogh/ui/icons";
import { useEffect, useState } from "react";
import { useCreateFile, useCreateProject, useProjects } from "../api/queries";
import { useApp } from "../state/app";

export function NewProjectDialog() {
  const open = useApp((s) => s.newProjectOpen);
  const setOpen = useApp((s) => s.setNewProjectOpen);
  const openFolder = useApp((s) => s.setOpenFolderOpen);
  const create = useCreateProject();
  const navigate = useNavigate();
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [touched, setTouched] = useState(false);

  useEffect(() => {
    if (open) {
      setName("");
      setDescription("");
      setTouched(false);
    }
  }, [open]);

  const error = touched && !name.trim() ? "Give your project a name." : null;
  const submit = () => {
    setTouched(true);
    if (!name.trim()) return;
    create.mutate(
      { name: name.trim(), description: description.trim() || undefined },
      {
        onSuccess: (p) => {
          setOpen(false);
          void navigate({ to: "/projects/$projectId", params: { projectId: p.id } });
        },
      },
    );
  };

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent
        title="New project"
        icon={<IconNewFolder />}
        footer={
          <>
            <Button
              variant="ghost"
              className="dialog-foot-start"
              icon={<IconOpenFolder />}
              onClick={() => {
                setOpen(false);
                openFolder(true);
              }}
            >
              Open existing folder
            </Button>
            <Button variant="ghost" onClick={() => setOpen(false)}>Cancel</Button>
            <Button variant="primary" loading={create.isPending} onClick={submit}>Create project</Button>
          </>
        }
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            submit();
          }}
          style={{ display: "contents" }}
        >
          <Field label="Name" htmlFor="np-name" error={error}>
            <Input id="np-name" autoFocus placeholder="e.g. Mobile app" value={name} invalid={!!error} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="Description (optional)" htmlFor="np-desc">
            <Input id="np-desc" placeholder="What are you designing?" value={description} onChange={(e) => setDescription(e.target.value)} />
          </Field>
          <button type="submit" hidden />
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function NewFileDialog() {
  const state = useApp((s) => s.newFile);
  const close = useApp((s) => s.closeNewFile);
  const openNewProject = useApp((s) => s.setNewProjectOpen);
  const projects = useProjects();
  const create = useCreateFile();
  const navigate = useNavigate();
  // Only the person's own choice is state, reset when the dialog opens: a refetch of the projects
  // while it's open must not wipe what they typed or picked (the default follows the data).
  const [picked, setProjectId] = useState("");
  const [name, setName] = useState("");
  const projectId = picked || state.projectId || projects.data?.[0]?.id || "";

  useEffect(() => {
    if (state.open) {
      setName("");
      setProjectId("");
    }
  }, [state.open]);

  const submit = () => {
    if (!projectId) return;
    create.mutate(
      { projectId, name: name.trim() || undefined },
      {
        onSuccess: (f) => {
          close();
          void navigate({ to: "/files/$fileId", params: { fileId: f.id } });
        },
      },
    );
  };

  const noProjects = projects.isSuccess && projects.data.length === 0;

  return (
    <Dialog open={state.open} onOpenChange={(o) => !o && close()}>
      <DialogContent
        title="New design file"
        icon={noProjects ? undefined : <IconNewFile />}
        width={noProjects ? "small" : "medium"}
        description={noProjects ? "You’ll need a project to store this file." : undefined}
        footer={
          noProjects ? (
            <Button
              variant="primary"
              onClick={() => {
                close();
                openNewProject(true);
              }}
            >
              Create a project first
            </Button>
          ) : (
            <>
              <Button variant="ghost" onClick={close}>Cancel</Button>
              <Button variant="primary" loading={create.isPending} disabled={!projectId} onClick={submit}>Create file</Button>
            </>
          )
        }
      >
        {noProjects ? null : (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              submit();
            }}
            style={{ display: "contents" }}
          >
            <Field label="Name" htmlFor="nf-name">
              <Input id="nf-name" autoFocus placeholder="Untitled" value={name} onChange={(e) => setName(e.target.value)} />
            </Field>
            <Field label="Project">
              <Select
                ariaLabel="Project"
                value={projectId}
                options={(projects.data ?? []).map((p) => ({ value: p.id, label: p.name }))}
                onChange={setProjectId}
              />
            </Field>
            <button type="submit" hidden />
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}
