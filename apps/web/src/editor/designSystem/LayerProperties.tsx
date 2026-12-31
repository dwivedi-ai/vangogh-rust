import type { ComponentPropertyType, Node, NodeId } from "@vangogh/engine";
import { Button, IconButton, Menu, MenuContent, MenuItem, MenuLabel, MenuSeparator, MenuTrigger, Section } from "@vangogh/ui";
import { IconClose, IconConvertToSlot, IconPlus } from "@vangogh/ui/icons";
import { inOneStep, run } from "../doc/actions";
import { useDoc } from "../doc/useFileSync";
import { PropertyGlyph } from "./PropertiesSection";
import { enclosingMain, orderedProperties, propertyName, propertyOwner, type PropertyDef } from "./properties";

/*
 * Wiring a layer of a main to a component property (Figma's "apply property" icons, § 3): its
 * visibility to a boolean, a text's content to a text property, a nested instance to an instance-
 * swap property, a frame to a slot. Figma puts these icons on the Appearance eye, the text content
 * field and the sidebar's top; vanGogh's panel has no eye or content field, so they sit together in
 * this section, shown only for layers inside a main. A wired field is a purple pill with the
 * property's name and an unwire ×; each menu can also create the property. One undo step each.
 */

type Field = "visible" | "characters" | "mainComponent" | "slot";

const FIELD: { field: Field; type: ComponentPropertyType; label: string; fits: (n: Node) => boolean }[] = [
  { field: "visible", type: "boolean", label: "Visibility", fits: () => true },
  { field: "characters", type: "text", label: "Text", fits: (n) => n.kind === "text" },
  { field: "mainComponent", type: "instanceSwap", label: "Instance", fits: (n) => n.kind === "instance" },
  { field: "slot", type: "slot", label: "Slot", fits: (n) => n.kind === "frame" },
];

const NEW_NAME: Record<Field, string> = { visible: "Show", characters: "Text", mainComponent: "Icon", slot: "Slot" };

export function LayerProperties({ node }: { node: Node }) {
  const main = useDoc((s) => (s.doc && !node.instanceSource ? enclosingMain(s.doc, node.id) : undefined));
  const props = useDoc((s) => {
    if (!s.doc || !main) return [];
    const owner = propertyOwner(s.doc, main.id);
    return owner ? orderedProperties(s.doc, owner) : [];
  }, (a, b) => a.length === b.length && a.every((p, i) => p.key === b[i]!.key && p.name === b[i]!.name));
  const owner = useDoc((s) => (s.doc && main ? propertyOwner(s.doc, main.id)?.id : undefined));
  if (!main || !owner) return null;
  const refs = node.componentPropertyReferences ?? {};
  const fields = FIELD.filter((f) => f.fits(node));
  return (
    <Section title="Component property">
      {fields.map((f) => (
        <FieldRow key={f.field} node={node} owner={owner} field={f.field} type={f.type} label={f.label} bound={refs[f.field] ?? null} props={props.filter((p) => p.def.type === f.type)} />
      ))}
    </Section>
  );
}

function bind(layer: NodeId, field: Field, key: string | null) {
  return run({ command: "component.bindProperty", args: { layer, field, key } });
}

/** Create a property of `type` named after the field and wire the layer to it: one step. */
async function createAndBind(owner: NodeId, layer: NodeId, field: Field, type: ComponentPropertyType, taken: readonly string[], node: Node) {
  const base = NEW_NAME[field];
  let name = base;
  for (let i = 2; taken.includes(name); i++) name = `${base} ${i}`;
  const defaultValue = type === "boolean" ? node.visible : type === "text" ? (node.text?.characters ?? "") : type === "instanceSwap" ? node.instance?.componentId : undefined;
  await inOneStep(async (group) => {
    const made = await run({ command: "component.addProperty", args: { id: owner, type, name, ...(defaultValue !== undefined ? { defaultValue } : {}) } }, { undoGroup: group });
    if (made) await run({ command: "component.bindProperty", args: { layer, field, key: name } }, { undoGroup: group });
  });
}

function FieldRow({ node, owner, field, type, label, bound, props }: { node: Node; owner: NodeId; field: Field; type: ComponentPropertyType; label: string; bound: string | null; props: PropertyDef[] }) {
  return (
    <div className="prop-row lprops__row">
      <span className="prop-label">{label}</span>
      {bound ? (
        <span className="lprops__pill" title={`Wired to the ${propertyName(bound)} property`}>
          <PropertyGlyph type={type} />
          <span className="u-truncate">{propertyName(bound)}</span>
          <IconButton label={`Unwire ${label.toLowerCase()} from ${propertyName(bound)}`} icon={<IconClose />} size="sm" tooltip={false} onClick={() => void bind(node.id, field, null)} />
        </span>
      ) : field === "slot" && !props.length ? (
        <Button variant="secondary" size="sm" onClick={() => void run({ command: "component.convertToSlot", args: { ids: [node.id] } })}>
          Convert to slot
        </Button>
      ) : (
        <Menu>
          <MenuTrigger asChild>
            <button type="button" className="lprops__apply" aria-label={`Apply ${type === "instanceSwap" ? "instance swap" : type} property to ${label.toLowerCase()}`}>
              <PropertyGlyph type={type} />
              Apply property
            </button>
          </MenuTrigger>
          <MenuContent align="end">
            {props.length ? <MenuLabel>Properties</MenuLabel> : null}
            {props.map((p) => (
              <MenuItem key={p.key} icon={<PropertyGlyph type={type} />} onSelect={() => void bind(node.id, field, p.key)}>
                {p.name}
              </MenuItem>
            ))}
            {props.length ? <MenuSeparator /> : null}
            <MenuItem icon={<IconPlus />} onSelect={() => void createAndBind(owner, node.id, field, type, props.map((p) => p.name), node)}>
              Create property
            </MenuItem>
            {field === "slot" ? (
              <MenuItem icon={<IconConvertToSlot />} onSelect={() => void run({ command: "component.convertToSlot", args: { ids: [node.id] } })}>Convert to slot</MenuItem>
            ) : null}
          </MenuContent>
        </Menu>
      )}
    </div>
  );
}
