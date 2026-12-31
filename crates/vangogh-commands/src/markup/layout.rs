use super::*;

impl Builder<'_, '_> {
    /// Count creations at this level for stacking. A patch can also change
    /// the layout inherited by a sibling element that names a child first.
    /// Keep diagnostics in source order by validating attributes in the normal pass.
    pub(super) fn prepare_parents(&mut self, elements: &[Element]) -> usize {
        let mut created = 0;
        for el in elements {
            let a = Attrs { el };
            let existing = a.str("id").ok().flatten().and_then(|s| s.parse().ok()).and_then(|id| self.ctx.doc.get(id));
            let Some(n) = existing else {
                created += 1;
                continue;
            };
            if n.kind.is_frame_like()
                && let Ok(Some(layout)) = a.str("layout")
                && let Ok(mode) = lm::parse_mode(&layout)
            {
                let mut parent = ParentLayout::of(n);
                if parent.mode.is_some() && mode.is_none() {
                    self.detached.extend(crate::layout::detached_children(self.ctx.doc, n.id));
                }
                parent.mode = mode;
                self.frames.insert(n.id, parent);
            }
            self.prepare_parents(&el.children);
        }
        created
    }

    /// Auto-layout settings of a frame (`layout`, `gap`, `padding`, …) onto `n.auto_layout`.
    fn auto_layout_attrs(&self, a: &Attrs, n: &mut Node, child_count: usize) -> Result<(), CommandError> {
        if !n.kind.is_frame_like() {
            return Ok(());
        }
        let at = |name: &str| a.pos_of(name);
        let mut al: AutoLayout = match a.str("layout")? {
            Some(m) => match lm::parse_mode(&m).map_err(|e| err(at("layout"), e))? {
                None => {
                    if let Some(k) = lm::FRAME_ATTRS.iter().skip(1).find(|k| a.has(k)) {
                        return Err(err(at(k), format!("{k} is an auto layout setting, but layout=\"none\"")));
                    }
                    n.auto_layout = None;
                    return Ok(());
                }
                Some(mode) => match n.auto_layout.clone() {
                    Some(mut al) => {
                        crate::layout::set_mode(&mut al, mode, child_count);
                        al
                    }
                    None => crate::layout::new_layout(mode, child_count),
                },
            },
            None => match &n.auto_layout {
                Some(al) => al.clone(),
                None => {
                    if let Some(k) = lm::FRAME_ATTRS.iter().find(|k| a.has(k)) {
                        return Err(err(
                            at(k),
                            format!(
                                "{k} is an auto layout setting; add layout=\"horizontal\", \"vertical\" or \"grid\""
                            ),
                        ));
                    }
                    return Ok(());
                }
            },
        };
        if let Some(g) = a.str("gap")? {
            if attrs::Keyword::Gap.accepts(&g) {
                if al.mode == LayoutMode::Grid {
                    return Err(err(
                        at("gap"),
                        "gap=auto distributes space in a stack. For a grid, set gap in px or use columnGap and rowGap.",
                    ));
                }
                al.main_align = MainAlign::SpaceBetween;
            } else {
                let v = quoted_num(&g)
                    .ok_or_else(|| err(at("gap"), "gap is a number of px, or \"auto\" (space between)"))?;
                crate::layout::fixed_gap(&mut al, v);
            }
        }
        crate::layout::alignment(
            &mut al,
            a.flag("wrap")?,
            a.num("crossGap")?,
            a.parsed("mainAlign", |v| lm::parse_main("mainAlign", v))?,
            a.parsed("crossAlign", |v| lm::parse_cross("crossAlign", v))?,
            a.parsed("wrapAlign", |v| lm::parse_main("wrapAlign", v))?,
        )
        .map_err(|(name, message)| err(at(name), message))?;
        assign(&mut al.padding, a.parsed("padding", lm::parse_padding)?);
        assign(&mut al.strokes_in_layout, a.flag("strokesInLayout")?);
        assign(&mut al.reverse_z, a.flag("reverseZ")?);
        for (name, columns) in [("columns", true), ("rows", false), ("columnGap", true), ("rowGap", false)] {
            let Some(v) = a.str(name)? else { continue };
            if al.mode != LayoutMode::Grid {
                return Err(err(at(name), format!("{name} is for layout=\"grid\"")));
            }
            let grid = al.grid.get_or_insert_default();
            let fr = vangogh_schema::GridTrack::Fr { fr: 1.0 };
            match (name.ends_with("Gap"), columns) {
                (false, true) => grid.columns = lm::parse_tracks(name, &v, fr).map_err(|e| err(at(name), e))?,
                (false, false) => {
                    grid.rows =
                        lm::parse_tracks(name, &v, vangogh_schema::GridTrack::Hug).map_err(|e| err(at(name), e))?
                }
                (true, _) => {
                    let g = quoted_num(&v).ok_or_else(|| err(at(name), format!("{name} is a number of px")))?;
                    if columns { grid.column_gap = g } else { grid.row_gap = g }
                }
            }
        }
        al.validate().map_err(|e| err(a.el.pos, e))?;
        n.auto_layout = Some(al);
        Ok(())
    }

    /// Auto layout, sizing (Fixed / Hug / Fill), min/max, absolute position, self alignment,
    /// grid placement and constraints, checked against the parent as it will be. Runs last, once
    /// every other attribute is on `n`.
    pub(super) fn layout_attrs(
        &mut self,
        a: &Attrs,
        n: &mut Node,
        parent: Option<NodeId>,
        child_count: usize,
        creating: bool,
    ) -> Result<(), CommandError> {
        let had_auto_layout = n.auto_layout.is_some();
        self.auto_layout_attrs(a, n, child_count)?;
        let parent_mode = parent.and_then(|p| self.parent_layout(p).mode);
        let in_auto_layout = parent_mode.is_some();
        let old_size = self.ctx.doc.get(n.id).map(|c| c.size);
        if let (Some(old), Some(t)) = (old_size, n.text.as_mut())
            && !a.has("resize")
        {
            t.resize = crate::layout::resized_text(t.resize, old, n.size);
        }
        let mut item = n.layout.unwrap_or_default();
        let (mut sh, mut sv) = lm::effective_sizing(n);
        // Without auto layout nothing hugs any more (Figma).
        if had_auto_layout && n.auto_layout.is_none() && n.text.is_none() {
            sh = if sh == Sizing::Hug { Sizing::Fixed } else { sh };
            sv = if sv == Sizing::Hug { Sizing::Fixed } else { sv };
        }
        let mut words = false;
        for (horizontal, sname, dname) in [(true, "sizingH", "w"), (false, "sizingV", "h")] {
            let explicit = match a.str(sname)? {
                Some(s) => Some(lm::parse_sizing(sname, &s).map_err(|e| err(a.pos_of(sname), e))?),
                None => None,
            };
            let (num, word) = a.dim(dname)?;
            let pos = if explicit.is_some() { a.pos_of(sname) } else { a.pos_of(dname) };
            let current = if horizontal { sh } else { sv };
            let want = explicit.or(word).or_else(|| {
                // A new auto-layout <Frame> without a size hugs its content.
                (creating && a.el.tag == "Frame" && n.auto_layout.is_some() && num.is_none()).then_some(Sizing::Hug)
            });
            let want = want.or_else(|| {
                // A new instance given a size on an axis its main hugs is resized (Figma).
                (creating && n.kind == NodeKind::Instance && num.is_some() && current == Sizing::Hug)
                    .then_some(Sizing::Fixed)
            });
            let want = want.or_else(|| {
                // A new size for a layer that hugged or filled makes it fixed (like resizing it);
                // the size it has, as the outline writes it, is no new size.
                let (old, v) = (old_size?, num?);
                let o = if horizontal { old.w } else { old.h };
                let can_fix = n.text.is_none() || current == Sizing::Fill;
                (can_fix && current != Sizing::Fixed && echoed(v, o) != o).then_some(Sizing::Fixed)
            });
            let Some(s) = want else { continue };
            match s {
                Sizing::Fill if !in_auto_layout => {
                    return Err(err(
                        pos,
                        format!(
                            "<{}> isn't inside auto layout, so it can't fill; give its parent layout=\"horizontal\" or \"vertical\"",
                            a.el.tag
                        ),
                    ));
                }
                Sizing::Hug if n.auto_layout.is_none() && n.text.is_none() => {
                    return Err(err(
                        pos,
                        format!("<{}> can't hug: only auto-layout frames and text size to their content", a.el.tag),
                    ));
                }
                _ => {}
            }
            if horizontal {
                sh = s
            } else {
                sv = s
            }
            words = true;
        }
        // Text hugs through its resize mode; its LayoutItem keeps only Fill or Fixed.
        let (resize, kh, kv) = lm::text_resize_for(sh, sv);
        match n.text.as_mut() {
            Some(t) => {
                if words {
                    t.resize = resize;
                }
                (item.sizing_h, item.sizing_v) = (kh, kv);
            }
            None => (item.sizing_h, item.sizing_v) = (sh, sv),
        }
        for (name, slot) in
            [("minW", &mut item.min_w), ("maxW", &mut item.max_w), ("minH", &mut item.min_h), ("maxH", &mut item.max_h)]
        {
            if let Some(v) = a.num_or_none(name)? {
                *slot = v;
            }
        }
        for (lo, hi, name) in [(item.min_w, item.max_w, "minW"), (item.min_h, item.max_h, "minH")] {
            if let (Some(lo), Some(hi)) = (lo, hi)
                && lo > hi
            {
                return Err(err(a.pos_of(name), format!("{name} is larger than max{}", &name[3..])));
            }
        }
        assign(&mut item.absolute, a.flag("absolute")?);
        let align = |name| a.parsed(name, |v| if v == "auto" { Ok(None) } else { lm::parse_cross(name, v).map(Some) });
        let line = |name| a.parsed(name, |v| lm::parse_grid_line(name, v));
        crate::layout::item_placement(
            &mut item,
            parent_mode,
            align("alignSelf")?,
            align("justifySelf")?,
            line("gridColumn")?,
            line("gridRow")?,
        )
        .map_err(|(name, message)| err(a.pos_of(name), message))?;
        item.validate().map_err(|e| err(a.el.pos, e))?;
        if let Some(c) = a.str("constraints")? {
            let c = lm::parse_constraints(&c).map_err(|e| err(a.pos_of("constraints"), e))?;
            n.constraints = (c != vangogh_schema::Constraints::default()).then_some(c);
        }
        n.layout = lm::clean_item(item);
        if n.kind.is_frame_like() {
            self.frames.insert(n.id, ParentLayout::of(n));
        }
        // A child that fills its parent's main axis while the parent hugs it makes the parent fixed
        // on that axis (Figma). On the cross axis Fill stretches to the line, which a hugging parent
        // sizes from its other children.
        if let (Some(p), Some(LayoutMode::Vertical | LayoutMode::Horizontal)) = (parent, parent_mode) {
            let horizontal = parent_mode == Some(LayoutMode::Horizontal);
            let s = if horizontal { item.sizing_h } else { item.sizing_v };
            if s == Sizing::Fill {
                self.filled.insert(p, horizontal);
            }
        }
        Ok(())
    }

    /// Resolve a frame once per patch instead of rescanning prior writes for every child.
    pub(super) fn parent_layout(&self, id: NodeId) -> ParentLayout {
        self.frames.get(&id).copied().or_else(|| self.ctx.doc.get(id).map(ParentLayout::of)).unwrap_or_default()
    }

    /// Patches can occur before or after a resize of an ancestor. An unrelated
    /// paint or name edit leaves all of the layer's pins in effect.
    pub(super) fn record_geometry(&mut self, a: &Attrs, old: &Node, n: Node) {
        let endpoints = n.kind == NodeKind::Line && ["x1", "x2", "y1", "y2"].iter().any(|key| a.has(key));
        let x = endpoints || a.has("x") || n.transform.e != old.transform.e;
        let y = endpoints || a.has("y") || n.transform.f != old.transform.f;
        let w = endpoints || a.has("w") || n.size.w != old.size.w;
        let h = endpoints || a.has("h") || n.size.h != old.size.h;
        if x || y || w || h || n.transform != old.transform {
            self.geometry.insert(n.id, GeometryEdit { x, y, w, h, ..GeometryEdit::of(&n) });
        }
    }

    /// A parent cannot hug its main axis while a child fills that axis.
    /// Resolve each parent once after all its layout writes are known.
    pub(super) fn fix_hugging_parents(&mut self) {
        let fix = |item: Option<LayoutItem>, horizontal: bool| -> Option<Option<LayoutItem>> {
            let mut it = item?;
            let slot = if horizontal { &mut it.sizing_h } else { &mut it.sizing_v };
            if *slot != Sizing::Hug {
                return None;
            }
            *slot = Sizing::Fixed;
            Some(lm::clean_item(it))
        };
        for op in self.ops.iter_mut().rev() {
            if self.filled.is_empty() {
                return;
            }
            match op {
                Op::Create { node } => {
                    if let Some(axis) = self.filled.remove(&node.id)
                        && let Some(next) = fix(node.layout, axis)
                    {
                        std::sync::Arc::make_mut(node).layout = next;
                    }
                }
                Op::Set { id, path, value, .. } if path == "layout" => {
                    if let Some(axis) = self.filled.remove(id)
                        && let Some(next) = fix(Option::deserialize(&**value).unwrap_or_default(), axis)
                    {
                        *value = std::sync::Arc::new(serde_json::json!(next));
                    }
                }
                _ => {}
            }
        }
        for (&id, &axis) in &self.filled {
            if let Some(next) = self.ctx.doc.get(id).and_then(|n| fix(n.layout, axis)) {
                self.ops.push(Op::set(id, "layout", next));
            }
        }
    }
}
