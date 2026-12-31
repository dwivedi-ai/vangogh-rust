import { ContextMenuItem, ContextMenuSeparator, MenuItem, MenuSeparator } from "@vangogh/ui";
import { useNavigate } from "../navigation";
import { IconFindFolder, IconOpenFolder, IconPencil, IconTrash, IconUnlink, IconZip } from "@vangogh/ui/icons";
import { useState } from "react";
import type { Project } from "../api";
import { reveal, useDeleteProject } from "../api/queries";
import { plural } from "../lib/text";
import { ConfirmDialog } from "./ConfirmDialog";

interface ProjectActionHandlers {
  open?: () => void;
  rename: () => void;
  reveal: () => void;
  remove: () => void;
  backup?: () => void;
}

/** The project actions as menu items, for a dropdown (`kind="menu"`) or a context menu. */
export function ProjectMenuItems({ project, actions, kind, readOnly = false }: {
  project: Project; actions: ProjectActionHandlers; kind: "menu" | "context"; readOnly?: boolean;
}) {
  const Item = kind === "menu" ? MenuItem : ContextMenuItem;
  const Sep = kind === "menu" ? MenuSeparator : ContextMenuSeparator;
  return (
    <>
      {actions.open ? (
        <Item icon={<IconOpenFolder />} onSelect={actions.open}>
          Open
        </Item>
      ) : null}
      <Item icon={<IconPencil />} onSelect={actions.rename} disabled={readOnly}>
        Rename
      </Item>
      <Item icon={<IconFindFolder />} onSelect={actions.reveal}>
        Reveal in folder
      </Item>
      {actions.backup && <Item icon={<IconZip />} onSelect={actions.backup}>
        Save backup…
      </Item>}
      <Sep />
      <Item icon={project.linked ? <IconUnlink /> : <IconTrash />} tone="danger" onSelect={actions.remove} disabled={readOnly && !project.linked}>
        {project.linked ? "Remove from workspace" : "Delete project"}
      </Item>
    </>
  );
}

/**
 * Delete (to trash) / remove (linked folder) with a confirmation, and reveal-in-folder. Returns
 * handlers plus the dialog element to render once. `leave` runs before the delete (e.g. go Home
 * when the open project is deleted, so its page doesn't refetch a project that is gone).
 */
export function useProjectActions(leave?: (p: Project) => void) {
  const del = useDeleteProject();
  const navigate = useNavigate();
  const [confirm, setConfirm] = useState<Project | null>(null);
  const dialog = (
    <ConfirmDialog
      open={confirm !== null}
      onOpenChange={(o) => !o && setConfirm(null)}
      title={confirm?.linked ? `Remove “${confirm?.name}” from the workspace?` : `Delete “${confirm?.name ?? ""}”?`}
      description={
        confirm?.linked
          ? `Its folder and files stay at ${confirm.path}. You can open it again with Open folder.`
          : `The project and its ${plural(confirm?.fileCount ?? 0, "file")} move to the trash. You can restore them from Trash.`
      }
      confirmLabel={confirm?.linked ? "Remove" : "Delete project"}
      onConfirm={() => {
        if (!confirm) return;
        leave?.(confirm);
        del.mutate(confirm);
      }}
    />
  );
  return {
    dialog,
    open: (p: Project) => void navigate({ to: "/projects/$projectId", params: { projectId: p.id } }),
    reveal: (p: Project) => reveal({ projectId: p.id }, `“${p.name}”`),
    remove: (p: Project) => setConfirm(p),
  };
}
