use super::*;

impl Builder<'_, '_> {
    /// The ops that link layer `n` (as built so far) to the styles and bind the variables its
    /// element names (`style="Body"`, `fill="{color/bg}"`), with `style.apply`'s and
    /// `variable.bind`'s checks.
    pub(super) fn design(&self, n: &Node, el: &Element) -> Result<Vec<Op>, CommandError> {
        let mut ops = crate::styles::link_ops(n, &el.ds.links).map_err(|e| err(el.pos, e.message))?;
        ops.extend(self.text_style_values(n, el));
        if !el.ds.bindings.is_empty() {
            let linked = crate::overrides::edited(n, ops.iter());
            ops.extend(
                crate::variables::bind_ops(self.ctx.doc, &linked, &el.bindings(&linked))
                    .map_err(|e| err(el.pos, e.message))?,
            );
        }
        Ok(ops)
    }

    /// A text style the element links: the layer takes the style's values now, as applying a
    /// style does (so a binding that detaches it in the same step keeps them — a line height in
    /// percent stays one). Type attributes the element also sets as plain values override the
    /// style, which detaches it (Figma): its variables stay bound except on those fields.
    fn text_style_values(&self, n: &Node, el: &Element) -> Vec<Op> {
        const TYPE_ATTRS: [(&str, &str); 7] = [
            ("font", "fontFamily"),
            ("size", "fontSize"),
            ("weight", "fontWeight"),
            ("lineHeight", "lineHeight"),
            ("letterSpacing", "letterSpacing"),
            ("paragraphSpacing", "paragraphSpacing"),
            ("paragraphIndent", "paragraphIndent"),
        ];
        let doc = self.ctx.doc;
        let Some(&(_, style)) = el.ds.links.iter().find(|(slot, _)| *slot == "text") else { return vec![] };
        let (Some(styled), Some(text)) =
            (doc.get(style).and_then(|s| s.style.as_ref()).and_then(|s| s.text.as_ref()), n.text.as_ref())
        else {
            return vec![];
        };
        let overridden: Vec<&str> = TYPE_ATTRS
            .iter()
            .filter(|(attr, field)| {
                el.attrs.iter().any(|(a, ..)| a == attr)
                    && !el.ds.bindings.iter().any(|(path, _)| path.strip_prefix("text.") == Some(*field))
            })
            .map(|(_, field)| *field)
            .collect();
        let mut with = text.clone();
        styled.apply_to(&mut with);
        let (own, mut json) = (serde_json::to_value(text).expect("text"), serde_json::to_value(&with).expect("text"));
        for field in &overridden {
            json[*field] = own.get(*field).cloned().unwrap_or(serde_json::Value::Null);
        }
        let with: TextData = serde_json::from_value(json).unwrap_or(with);
        let mut ops = vec![];
        if Some(&with) != n.text.as_ref() {
            ops.push(Op::set(n.id, "text", with));
        }
        if !overridden.is_empty() {
            let mut refs = n.styles.as_deref().cloned().unwrap_or_default();
            crate::bindings::set_link(&mut refs, "text", None);
            let mut b = n.bound_variables.clone().unwrap_or_default();
            if let Some(s) = doc.get(style) {
                b.extend(crate::bindings::bindings_for_layer(s, "text"));
            }
            b.retain(|path, _| !overridden.iter().any(|f| path.strip_prefix("text.") == Some(*f)));
            ops.push(Op::set(n.id, "styles", crate::bindings::refs_value(refs)));
            ops.push(Op::set(n.id, "boundVariables", (!b.is_empty()).then_some(b)));
        }
        ops
    }

    /// A new `<Instance>`: of the component it names, showing the variant and property values
    /// its attributes ask for.
    pub(super) fn new_instance(
        &self,
        el: &Element,
        a: &Attrs,
        id: NodeId,
        parent: NodeId,
        index: FractionalIndex,
    ) -> Result<Node, CommandError> {
        let doc = self.ctx.doc;
        let label = a.str("component")?.ok_or_else(|| {
            err(el.pos, "<Instance> needs component=\"…\": a component's name (see the design system) or id")
        })?;
        let main = crate::ds_names::find_component(doc, &label).map_err(|e| err(a.pos_of("component"), e.message))?;
        let props = self.instance_props(el, main)?;
        let (main, values) =
            crate::variants::choose(doc, main, &BTreeMap::new(), &props).map_err(|e| err(el.pos, e.message))?;
        if self.ctx.doc.enclosing_component(parent).is_some_and(|m| m == main || self.ctx.doc.is_ancestor(main, m)) {
            return Err(err(el.pos, "a main component can't contain an instance of itself"));
        }
        let mut n = crate::components::new_instance(doc, id, main, parent, index);
        n.instance.as_mut().expect("an instance").component_properties =
            self.unset_defaults(main, values, &BTreeMap::new());
        // It looks like its main (fills, bindings, auto layout…) before the markup changes it, so
        // only the changes become overrides: binding its height keeps the main's other bindings.
        if let Some(m) = doc.get(main) {
            let name = std::mem::take(&mut n.name);
            vangogh_doc::take_from_main(&mut n, m);
            n.name = name; // an instance is named after its component, not its variant
        }
        // Its resizing is its main's until the markup changes it (the instance pass copies it
        // too): `h=44` on an instance whose main hugs makes it fixed, as resizing it does.
        if let Some(m) = doc.get(main).and_then(|m| m.layout) {
            let mut item = n.layout.unwrap_or_default();
            (item.sizing_h, item.sizing_v) = (m.sizing_h, m.sizing_v);
            n.layout = lm::clean_item(item);
        }
        Ok(n)
    }

    /// `values` without the defaults of `main`'s properties that `had` doesn't set: the outline
    /// writes every text property, and writing one back as it shows sets nothing.
    fn unset_defaults(
        &self,
        main: NodeId,
        mut values: BTreeMap<String, vangogh_schema::ComponentPropertyValue>,
        had: &BTreeMap<String, vangogh_schema::ComponentPropertyValue>,
    ) -> BTreeMap<String, vangogh_schema::ComponentPropertyValue> {
        let props = crate::ds_names::props(self.ctx.doc, crate::ds_names::owner(self.ctx.doc, main));
        values.retain(|k, v| {
            had.contains_key(k)
                || props.iter().find(|p| p.key == *k).is_none_or(|p| p.def.default_value.as_ref() != Some(v))
        });
        values
    }

    /// An `<Instance>`'s property attributes (`Label="Save"`, `variant="primary"`), as
    /// `instance.setProperties` takes them: key → value.
    fn instance_props(&self, el: &Element, main: NodeId) -> Result<BTreeMap<String, serde_json::Value>, CommandError> {
        use vangogh_schema::ComponentPropertyType as T;
        let doc = self.ctx.doc;
        let owner = crate::ds_names::owner(doc, main);
        let props = crate::ds_names::props(doc, owner);
        let mut out = BTreeMap::new();
        for (attr, value, pos) in &el.ds.props {
            let Some(p) = props.iter().find(|p| p.attr == *attr || p.name == *attr || p.key == *attr) else {
                let names: Vec<&str> =
                    props.iter().filter(|p| p.def.kind != T::Slot).map(|p| p.attr.as_str()).collect();
                let takes = if names.is_empty() { "no properties".to_string() } else { names.join(", ") };
                return Err(err(
                    *pos,
                    format!(
                        "{} has no property {attr:?}; it takes {takes}",
                        crate::ds_names::component_label(doc, owner)
                    ),
                ));
            };
            let text = match value {
                Value::Str(s) => s.clone(),
                Value::Num(v) => v.to_string(),
                Value::Flag => "true".into(),
            };
            let json = match p.def.kind {
                T::Boolean => match text.as_str() {
                    "true" => serde_json::Value::Bool(true),
                    "false" => serde_json::Value::Bool(false),
                    _ => return Err(err(*pos, format!("{attr} is true or false"))),
                },
                T::InstanceSwap => {
                    let c = crate::ds_names::find_component(doc, &text).map_err(|e| err(*pos, e.message))?;
                    serde_json::Value::String(c.to_string())
                }
                T::Slot => return Err(err(*pos, format!("{attr} is a slot: put layers in it (by its id)"))),
                T::Text | T::Variant => serde_json::Value::String(text),
            };
            out.insert(p.key.clone(), json);
        }
        Ok(out)
    }

    /// Ops for an existing `<Instance>`'s component and property values (a variant switch or a
    /// swap when they name another main). Setting a root's instance data makes it the command's
    /// own, so record its other attributes (`patched`) as overrides here.
    pub(super) fn instance_values(
        &mut self,
        el: &Element,
        a: &Attrs,
        current: &Node,
        patched: &Node,
    ) -> Result<(), CommandError> {
        let doc = self.ctx.doc;
        let id = current.id;
        let label = a.str("component")?;
        if label.is_none() && el.ds.props.is_empty() {
            return Ok(());
        }
        let Some(main) = doc.main_component(id) else {
            return Err(err(
                el.pos,
                format!("the main component of {id} is missing (component.restore brings it back)"),
            ));
        };
        let mut data = current.instance.as_deref().cloned().expect("an instance");
        let base = match &label {
            None => main,
            Some(l) => {
                let found =
                    crate::ds_names::find_component(doc, l).map_err(|e| err(a.pos_of("component"), e.message))?;
                let owner = crate::ds_names::owner;
                // `Button` names the set the instance's variant is in: that variant, until a
                // variant property says otherwise.
                if !l.contains('[') && owner(doc, found) == owner(doc, main) { main } else { found }
            }
        };
        let props = self.instance_props(el, base)?;
        let (target, values) = crate::variants::choose(doc, base, &data.component_properties, &props)
            .map_err(|e| err(el.pos, e.message))?;
        let values = self.unset_defaults(target, values, &data.component_properties);
        if target != main {
            use crate::instances::Carry;
            let carry = if crate::ds_names::owner(doc, target) == crate::ds_names::owner(doc, main) {
                Carry::Variant
            } else {
                Carry::Swap
            };
            let ops =
                crate::instances::swap_ops(self.ctx, id, target, values, carry).map_err(|e| err(el.pos, e.message))?;
            self.ops.extend(ops);
            return Ok(());
        }
        // The registry records edits to nested instances on their outer owner.
        // Their own override lists are inherited from the main component.
        let own =
            if current.instance_source.is_none() { crate::overrides::root_units(current, patched) } else { vec![] };
        if values == data.component_properties && own.is_empty() {
            return Ok(());
        }
        data.component_properties = values;
        if !own.is_empty() {
            let list = data.overrides.entry(String::new()).or_default();
            list.extend(own);
            list.sort();
            list.dedup();
        }
        self.ops.push(Op::set(id, "instance", data));
        Ok(())
    }
}
