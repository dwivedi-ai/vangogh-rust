import type { NodeId } from "@vangogh/engine";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@vangogh/ui";
import { IconNumber, IconPalette, IconText, IconToggleOff } from "@vangogh/ui/icons";
import type { ReactNode } from "react";
import * as cmd from "./variableCommands";
import { TYPE_LABEL, TYPES } from "./variables";

/** "+ Create variable" ▸ type: the new variable, in `collection` (null: the file's first, or a new one) and `group`. */
export function CreateVariableMenu({ collection, group, onCreated, children }: { collection: NodeId | null; group: string; onCreated?: (id: NodeId) => void; children: ReactNode }) {
  return (
    <Menu>
      <MenuTrigger asChild>{children}</MenuTrigger>
      <MenuContent align="start">
        {TYPES.map((t) => (
          <MenuItem
            key={t}
            icon={{ color: <IconPalette />, float: <IconNumber />, string: <IconText />, boolean: <IconToggleOff /> }[t]}
            onSelect={() =>
              void cmd.createVariable(collection, t, group).then((id) => {
                if (id) onCreated?.(id);
              })
            }
          >
            {TYPE_LABEL[t]}
          </MenuItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

