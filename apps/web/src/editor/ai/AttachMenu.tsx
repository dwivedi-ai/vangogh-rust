import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger, Tooltip } from "@vangogh/ui";
import { IconAddImage, IconAttach, IconCommand, IconMention, IconPlus, IconRemember, IconResearchPlan } from "@vangogh/ui/icons";
import { MAX_IMAGES } from "./composerImages";

/** "+": everything the person can add to the next request, in one menu. Each entry keeps
 * the behaviour of the control it replaces (attach selection, image picker, `@`, `/`). */
export function AttachMenu({ layer, images, imagesAllowed, onAttachLayer, onAddImage, onMention, onCommand }: {
  /** The one selected layer that can be attached, if any. */
  layer: { name: string } | null;
  images: number;
  imagesAllowed: boolean;
  onAttachLayer: () => void;
  onAddImage: () => void;
  onMention: () => void;
  onCommand: (name: "" | "research" | "remember") => void;
}) {
  const full = images >= MAX_IMAGES;
  return (
    <Menu>
      <Tooltip content="Add to request">
        <MenuTrigger asChild>
          <button type="button" className="composer__add" aria-label="Add to request"><IconPlus aria-hidden /></button>
        </MenuTrigger>
      </Tooltip>
      <MenuContent align="start" side="top" className="composer-menu">
        <MenuItem icon={<IconAttach />} disabled={!layer} onSelect={onAttachLayer}
          hint={layer ? undefined : "Select one layer"}>
          {layer ? `Attach ${layer.name}` : "Attach selection"}
        </MenuItem>
        <MenuItem icon={<IconAddImage />} disabled={full || !imagesAllowed} onSelect={onAddImage}
          hint={!imagesAllowed ? "Text only" : full ? `${MAX_IMAGES} attached` : `Up to ${MAX_IMAGES}`}>
          Add image
        </MenuItem>
        <MenuItem icon={<IconMention />} hint="@" onSelect={onMention}>Mention a layer or screen</MenuItem>
        <MenuSeparator />
        <MenuItem icon={<IconCommand />} hint="/" onSelect={() => onCommand("")}>Skills</MenuItem>
        <MenuItem icon={<IconResearchPlan />} hint="/research" onSelect={() => onCommand("research")}>Research plan</MenuItem>
        <MenuItem icon={<IconRemember />} hint="/remember" onSelect={() => onCommand("remember")}>Save a decision</MenuItem>
      </MenuContent>
    </Menu>
  );
}
