---
name: extract-component
description: Make a main component from the selected layer and replace its look-alike copies on the page with instances that keep their own texts.
scope: page
mode: suggest
---
## Steps
1. Read the page with get_outline and find the selected layer's copies: frames with the same name and the same layers (their texts may differ).
2. Make the selected layer the main component in place: component_create {ids: [it]}.
3. For each text that differs between the copies, add a text property and wire it: component_addProperty {id: main, name, type: "text", defaultValue} then component_bindProperty {layer: the text, field: "characters", key: name}.
4. Replace every copy: instance_create {component: main, parent: the copy's parent, position: the copy's index} (x/y outside auto layout), instance_setProperties with the copy's texts, then node_delete the copy. Send all of it in one response.

## Rules
- The page must look the same afterwards: same order, sizes, texts and colours.
- Keep the copies' bound variables and text styles in the main; name properties after what they hold ("Label", "Value").
