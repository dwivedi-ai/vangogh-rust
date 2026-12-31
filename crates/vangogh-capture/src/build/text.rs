//! Recover rich text when the rendered lines match, otherwise preserve the browser fragments.
use super::*;

/// One text node's part of a paragraph: its layout object and where its characters start in
/// the paragraph's characters (UTF-16; may be negative before leading whitespace is trimmed).
struct Piece {
    li: usize,
    at: isize,
    len: usize,
    style: TextStyle,
}

/// A line of a block as Chrome laid it out: its fragments' extent and characters.
#[derive(Debug, Clone, Copy)]
struct Line {
    /// Top of the line's first fragment (its glyph box: baseline − ascent).
    first_box_top: f64,
    first: usize,
    last: usize,
    top: f64,
    bottom: f64,
    left: f64,
    right: f64,
}

impl Builder<'_> {
    /// A text node's rendered characters (UTF-16, the text boxes' offsets). Where white space
    /// collapses, Chrome keeps a newline as the one space it stands for: it becomes a space.
    fn text16(&self, node: usize, tl: usize) -> Vec<u16> {
        let mut u = self.page.utf16(tl);
        let collapses = matches!(self.st(tl, "white-space"), "normal" | "nowrap" | "")
            || self.st(tl, "white-space").starts_with("normal");
        if collapses && self.page.nodes[node].kind == NodeType::Text {
            for c in &mut u {
                if *c == b'\n' as u16 || *c == b'\t' as u16 || *c == b'\r' as u16 {
                    *c = b' ' as u16;
                }
            }
        }
        u
    }

    /// The base text style of layout object `li` (an element or a text node).
    fn text_data(&self, li: usize) -> TextData {
        let st = |p: &str| self.st(li, p);
        let size = css::px(st("font-size")).unwrap_or(16.0);
        let weight = css::num(st("font-weight")).unwrap_or(400.0).clamp(1.0, 1000.0) as u16;
        let italic = matches!(st("font-style"), "italic") || st("font-style").starts_with("oblique");
        let node = &self.page.nodes[self.page.layouts[li].node];
        let drawn = self.page.file.text_fonts.get(&node.backend.to_string()).map(Vec::as_slice);
        let family = self.fonts.family_for(st("font-family"), st("font-weight"), st("font-style"), drawn);
        let mut t = TextData {
            font_family: family,
            font_weight: weight,
            italic,
            font_size: size,
            line_height: css::px(st("line-height")).map(TextLength::Px),
            letter_spacing: TextLength::Px(css::px(st("letter-spacing")).unwrap_or(0.0)),
            align: match st("text-align") {
                "center" | "-webkit-center" => TextAlign::Center,
                "right" | "end" | "-webkit-right" => TextAlign::Right,
                "justify" => TextAlign::Justify,
                _ => TextAlign::Left,
            },
            ..Default::default()
        };
        if st("text-decoration-line").contains("underline") {
            t.decoration = TextDecoration::Underline;
        } else if st("text-decoration-line").contains("line-through") {
            t.decoration = TextDecoration::Strikethrough;
        }
        t
    }

    fn text_color(&self, li: usize) -> Color {
        css::color(self.st(li, "color")).unwrap_or(Color::BLACK)
    }

    /// Underline/strike-through drawn by an ancestor up to (and including) block `root`
    /// (`text-decoration` isn't inherited, it propagates to the text inside).
    fn decoration(&self, text_node: usize, root: usize) -> TextDecoration {
        let mut at = self.page.nodes[text_node].parent;
        while let Some(i) = at {
            if let Some(li) = self.page.nodes[i].layout {
                let d = self.st(li, "text-decoration-line");
                if d.contains("underline") {
                    return TextDecoration::Underline;
                }
                if d.contains("line-through") {
                    return TextDecoration::Strikethrough;
                }
            }
            if i == root {
                break;
            }
            let display = self.page.nodes[i].layout.map(|li| self.st(li, "display")).unwrap_or("contents");
            if !matches!(display, "inline" | "contents") {
                break;
            }
            at = self.page.nodes[i].parent;
        }
        TextDecoration::None
    }

    /// Whether element `i` holds only text and plain inline elements (one text block).
    pub(super) fn is_paragraph_root(&self, i: usize) -> bool {
        let Some(li) = self.page.nodes[i].layout else { return false };
        let display = self.st(li, "display");
        if !(is_block_container(display) || is_flex_or_grid(display)) {
            return false;
        }
        let mut has_text = false;
        self.inline_only(i, &mut has_text, true) && has_text
    }

    fn inline_only(&self, i: usize, has_text: &mut bool, root: bool) -> bool {
        for &c in &self.page.nodes[i].children {
            let n = &self.page.nodes[c];
            match n.kind {
                NodeType::Text => {
                    if let Some(tl) = n.layout
                        && !self.page.layouts[tl].boxes.is_empty()
                    {
                        *has_text = true;
                    }
                }
                NodeType::Other => {}
                NodeType::Element => {
                    if root && n.name == "::marker" {
                        continue;
                    }
                    if SKIP.contains(&n.name.as_str()) {
                        continue;
                    }
                    let Some(cl) = n.layout else {
                        // Box-less: fine if nothing inside has a box either (`display: none`).
                        if self.has_box_inside(c) {
                            return false;
                        }
                        continue;
                    };
                    let d = self.st(cl, "display");
                    if d == "none" {
                        continue;
                    }
                    if n.name == "BR" {
                        continue;
                    }
                    if d != "inline" || inline_atomic(&n.name) || n.name.starts_with("::") {
                        return false;
                    }
                    if !self.inline_only(c, has_text, false) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn has_box_inside(&self, i: usize) -> bool {
        self.page.nodes[i].children.iter().any(|&c| self.page.nodes[c].layout.is_some() || self.has_box_inside(c))
    }

    /// Whether an inline element draws a box or shifts text (backgrounds/borders/padding,
    /// `vertical-align`), which a paragraph layer can't reproduce.
    fn inline_box(&self, li: usize) -> (bool, bool) {
        let st = |p: &str| self.st(li, p);
        let paints = visible_color(st("background-color")).is_some()
            || ["top", "right", "bottom", "left"].iter().any(|s| {
                !matches!(st(&format!("border-{s}-style")), "none" | "")
                    && css::px(st(&format!("border-{s}-width"))).unwrap_or(0.0) > 0.0
            });
        let shifts = ["padding-left", "padding-right", "margin-left", "margin-right"]
            .iter()
            .any(|p| css::px(st(p)).unwrap_or(0.0).abs() > 0.01)
            || !matches!(st("vertical-align"), "baseline" | "")
            || ["border-left-width", "border-right-width"].iter().any(|p| {
                css::px(st(p)).unwrap_or(0.0) > 0.0 && !matches!(st(&p.replace("width", "style")), "none" | "")
            });
        (paints, shifts)
    }

    /// The inline elements and text nodes under paragraph root `i`, in order.
    fn collect_inline(&self, i: usize, texts: &mut Vec<usize>, inlines: &mut Vec<usize>, brs: &mut Vec<usize>) {
        for &c in &self.page.nodes[i].children {
            let n = &self.page.nodes[c];
            match n.kind {
                NodeType::Text => {
                    if n.layout.is_some() {
                        texts.push(c);
                    }
                }
                NodeType::Element if n.name == "BR" => {
                    if n.layout.is_some() {
                        texts.push(c);
                        brs.push(c);
                    }
                }
                NodeType::Element if n.layout.is_some() && n.name != "::marker" => {
                    inlines.push(c);
                    self.collect_inline(c, texts, inlines, brs);
                }
                _ => {}
            }
        }
    }

    /// One text layer for block `i` when Skia wraps it like Chrome, else line fragments; plus
    /// the boxes its inline elements draw, and its list marker.
    pub(super) fn paragraph(&mut self, i: usize, li: usize) -> Vec<BNode> {
        let page = self.page;
        let (mut texts, mut inlines, mut brs) = (vec![], vec![], vec![]);
        self.collect_inline(i, &mut texts, &mut inlines, &mut brs);
        let mut out = vec![];
        // List markers and pseudo-elements with boxes are drawn separately.
        for &c in &page.nodes[i].children {
            if page.nodes[c].name == "::marker"
                && let Some(ml) = page.nodes[c].layout
            {
                out.extend(self.marker(c, ml));
            }
        }
        let mut shifts = false;
        for &e in &inlines {
            let Some(el) = page.nodes[e].layout else { continue };
            let (paints, shift) = self.inline_box(el);
            shifts |= shift;
            if paints {
                out.extend(self.inline_rects(e, el));
            }
        }
        self.stats.text.paragraphs += 1;
        let base = self.text_data(li);
        let base_color = self.text_color(li);
        // Characters and runs.
        let mut chars16: Vec<u16> = vec![];
        let mut pieces: Vec<Piece> = vec![];
        for &t in &texts {
            let tl = page.nodes[t].layout.unwrap();
            let u = self.text16(t, tl);
            if u.is_empty() {
                continue;
            }
            let at = chars16.len() as isize;
            chars16.extend_from_slice(&u);
            let td = self.text_data(tl);
            let col = self.text_color(tl);
            let mut style = TextStyle::default();
            if td.font_family != base.font_family {
                style.font_family = Some(td.font_family.clone());
            }
            if td.font_weight != base.font_weight {
                style.font_weight = Some(td.font_weight);
            }
            if td.italic != base.italic {
                style.italic = Some(td.italic);
            }
            if td.font_size != base.font_size {
                style.font_size = Some(td.font_size);
            }
            if td.letter_spacing != base.letter_spacing {
                style.letter_spacing = Some(td.letter_spacing);
            }
            let deco = if page.nodes[t].kind == NodeType::Text { self.decoration(t, i) } else { TextDecoration::None };
            if deco != base.decoration {
                style.decoration = Some(deco);
            }
            if col != base_color {
                style.fills = Some(vec![Paint::solid(col)]);
            }
            pieces.push(Piece { li: tl, at, len: u.len(), style });
        }
        // Collapse white space the way Chrome drew it (the layout text keeps some of what CSS
        // collapses), keeping a map from layout offsets to offsets in the layer's characters.
        let ws = self.st(li, "white-space");
        let collapse = !(ws.starts_with("pre") || ws == "break-spaces");
        let sp = b' ' as u16;
        let nl = b'\n' as u16;
        let mut kept: Vec<u16> = Vec::with_capacity(chars16.len());
        let mut map: Vec<usize> = Vec::with_capacity(chars16.len() + 1);
        for &c in &chars16 {
            map.push(kept.len());
            let drop = collapse && c == sp && kept.last().is_none_or(|&p| p == sp || p == nl);
            if !drop {
                if collapse && c == nl && kept.last() == Some(&sp) {
                    kept.pop(); // no space before a line break
                }
                kept.push(c);
            }
        }
        map.push(kept.len());
        while kept.last().is_some_and(|&c| c == sp || c == nl) {
            kept.pop();
        }
        if kept.is_empty() {
            return out;
        }
        let total = kept.len();
        let at = |raw: isize| -> usize { map[(raw.max(0) as usize).min(map.len() - 1)].min(total) };
        let chars16 = kept;
        let characters = String::from_utf16_lossy(&chars16);
        let mut t = base.clone();
        t.characters = characters;
        t.runs = pieces
            .iter()
            .filter(|p| p.style != TextStyle::default())
            .filter_map(|p| {
                let (s, e) = (at(p.at), at(p.at + p.len as isize));
                (s < e).then(|| TextRun { start: s as u32, end: e as u32, style: p.style.clone() })
            })
            .collect();
        t.normalize();
        // Chrome's lines.
        let mut boxes: Vec<(Rect, usize, usize)> = vec![]; // (box, start, end in characters)
        for p in &pieces {
            for b in &page.layouts[p.li].boxes {
                let (s, e) = (at(p.at + b.start as isize), at(p.at + (b.start + b.len) as isize));
                if s >= total || e <= s {
                    continue;
                }
                boxes.push((b.bounds, s, e));
            }
        }
        let lines = group_lines(&boxes, &chars16);
        if lines.is_empty() {
            return out;
        }
        let multiline = lines.len() > 1;
        if multiline {
            self.stats.text.multiline += 1;
        }
        let order = pieces.iter().map(|p| self.order_key(p.li)).min().unwrap_or(0);
        if shifts {
            self.stats.text.fallback_inline_box += 1;
            out.extend(self.fragments_of(&texts, i));
            return out;
        }
        // Where the block's text goes.
        let b = page.layouts[li].bounds;
        let display = self.st(li, "display");
        let pad = |s: &str| css::px(self.st(li, &format!("padding-{s}"))).unwrap_or(0.0);
        let bw = |s: &str| {
            if matches!(self.st(li, &format!("border-{s}-style")), "none" | "") {
                0.0
            } else {
                css::px(self.st(li, &format!("border-{s}-width"))).unwrap_or(0.0)
            }
        };
        let content = Rect::new(
            b.x + pad("left") + bw("left"),
            b.y + pad("top") + bw("top"),
            (b.w - pad("left") - pad("right") - bw("left") - bw("right")).max(1.0),
            (b.h - pad("top") - pad("bottom") - bw("top") - bw("bottom")).max(1.0),
        );
        let first = lines[0];
        let last = *lines.last().unwrap();
        let line_h = t.line_height_px(t.font_size).unwrap_or(first.bottom - first.top);
        if t.line_height.is_none() {
            // `normal`: the distance between lines, else the line's own box.
            let lh = if multiline { lines[1].top - lines[0].top } else { first.bottom - first.top };
            t.line_height = Some(TextLength::Px(round64(lh)));
        }
        let (rect, resize) = if is_flex_or_grid(display) {
            // An anonymous item: it hugs its text.
            let left = lines.iter().map(|l| l.left).fold(f64::MAX, f64::min);
            let right = lines.iter().map(|l| l.right).fold(f64::MIN, f64::max);
            let top = first.top - (line_h - (first.bottom - first.top)) / 2.0;
            let r = Rect::new(left, top, (right - left).max(1.0), (last.top - first.top + line_h).max(1.0));
            (r, if multiline { TextResize::AutoHeight } else { TextResize::AutoWidth })
        } else {
            let indent = css::px(self.st(li, "text-indent")).unwrap_or(0.0);
            t.paragraph_indent = indent.max(0.0);
            (content, TextResize::AutoHeight)
        };
        t.resize = resize;
        if resize == TextResize::AutoWidth {
            t.align = TextAlign::Left;
        }
        let mut node = BNode::new(BKind::Text, text_name(&t.characters), rect);
        node.dom = Some(i);
        node.order = order;
        node.fills = vec![Paint::solid(base_color)];
        node.paragraph = true;
        // Verify: Skia must break the lines where Chrome did.
        let tv = std::time::Instant::now();
        let ok = verify_lines(&t, rect.w, &lines, content, display);
        PROF.with(|p| p.borrow_mut().0 += tv.elapsed().as_secs_f64());
        if ok {
            self.stats.text.verified += 1;
            if multiline {
                self.stats.text.multiline_verified += 1;
            }
            // The first line's top: Chrome's line box (half-leading above the glyph box), then
            // the baseline put where Chrome drew it.
            let glyph_h = first.bottom - first.top;
            let lh = t.line_height_px(t.font_size).unwrap_or(glyph_h);
            node.rect.y = first.top - (lh - glyph_h) / 2.0;
            node.flow = Some(node.rect);
            let width = (t.resize != TextResize::AutoWidth).then_some(rect.w);
            if let Some(y) = baseline_y(&t, width, first.first_box_top) {
                node.rect.y = y;
            }
            node.text = Some(t);
            out.push(node);
        } else {
            self.stats.text.fallback_wrap += 1;
            out.extend(self.fragments_of(&texts, i));
        }
        out
    }

    fn fragments_of(&mut self, texts: &[usize], root: usize) -> Vec<BNode> {
        let mut out = vec![];
        for &t in texts {
            let Some(tl) = self.page.nodes[t].layout else { continue };
            if self.page.nodes[t].kind != NodeType::Text {
                continue;
            }
            let deco = self.decoration(t, root);
            for mut f in self.fragments(tl, tl) {
                if let Some(td) = &mut f.text {
                    td.decoration = deco;
                }
                out.push(f);
            }
        }
        out
    }

    /// One single-line text layer per line fragment of text layout object `tl`.
    pub(super) fn fragments(&mut self, tl: usize, _style_li: usize) -> Vec<BNode> {
        let page = self.page;
        let l = &page.layouts[tl];
        if l.boxes.is_empty() || matches!(self.st(tl, "visibility"), "hidden" | "collapse") {
            return vec![];
        }
        let u = self.text16(l.node, tl);
        let base = self.text_data(tl);
        let color = self.text_color(tl);
        let mut out = vec![];
        for b in &l.boxes {
            let end = (b.start + b.len).min(u.len());
            if b.start >= end {
                continue;
            }
            let s = String::from_utf16_lossy(&u[b.start..end]);
            if s.trim().is_empty() {
                continue;
            }
            let mut t = base.clone();
            t.characters = s.trim_end_matches(['\n', '\r']).to_string();
            t.resize = TextResize::AutoWidth;
            t.align = TextAlign::Left;
            // The fragment's box is the font's ascent + descent: lay the line out exactly there.
            t.line_height = Some(TextLength::Px(b.bounds.h.max(1.0)));
            t.paragraph_indent = 0.0;
            let mut node = BNode::new(BKind::Text, text_name(&t.characters), b.bounds);
            node.flow = Some(b.bounds);
            if let Some(y) = baseline_y(&t, None, b.bounds.y) {
                node.rect.y = y;
            }
            node.order = self.order_key(tl);
            node.fills = vec![Paint::solid(color)];
            node.dom = Some(l.node);
            node.text = Some(t);
            self.stats.text.fragments += 1;
            out.push(node);
        }
        out
    }

    /// The boxes an inline element draws (backgrounds/borders), one per line it spans.
    fn inline_rects(&mut self, e: usize, el: usize) -> Vec<BNode> {
        let page = self.page;
        let mut texts = vec![];
        let (mut inl, mut brs) = (vec![], vec![]);
        self.collect_inline(e, &mut texts, &mut inl, &mut brs);
        let mut per_line: Vec<Rect> = vec![];
        for t in texts {
            let Some(tl) = page.nodes[t].layout else { continue };
            for b in &page.layouts[tl].boxes {
                match per_line.iter_mut().find(|r| (r.y - b.bounds.y).abs() < b.bounds.h / 2.0) {
                    Some(r) => *r = r.union(&b.bounds),
                    None => per_line.push(b.bounds),
                }
            }
        }
        let bounds = page.layouts[el].bounds;
        let pad = |s: &str| css::px(self.st(el, &format!("padding-{s}"))).unwrap_or(0.0);
        let rects: Vec<Rect> = if per_line.len() <= 1 {
            vec![bounds]
        } else {
            per_line
                .into_iter()
                .map(|r| {
                    Rect::new(
                        r.x - pad("left"),
                        r.y - pad("top"),
                        r.w + pad("left") + pad("right"),
                        r.h + pad("top") + pad("bottom"),
                    )
                })
                .collect()
        };
        let mut out = vec![];
        for r in rects {
            let mut n = BNode::new(BKind::Rect, layer_name(page, e), r);
            n.dom = Some(e);
            n.layout = Some(el);
            n.order = self.order_key(el);
            self.paint_box(el, &mut n);
            n.clips = false;
            n.rect = r;
            n.decoration = true;
            out.push(n);
        }
        out
    }

    /// A list item's marker (`::marker` has a box but no text in the snapshot).
    pub(super) fn marker(&mut self, m: usize, ml: usize) -> Option<BNode> {
        let page = self.page;
        let li_node = page.nodes[m].parent?;
        let lil = page.nodes[li_node].layout?;
        let kind = self.st(lil, "list-style-type");
        let text = match kind {
            "none" | "" => return None,
            "disc" => "•".to_string(),
            "circle" => "◦".to_string(),
            "square" => "▪".to_string(),
            _ => {
                // Numbered: its position among the list's items (respects `start`).
                let parent = page.nodes[li_node].parent?;
                let start: i64 = page.nodes[parent].attr("start").and_then(|s| s.parse().ok()).unwrap_or(1);
                let k = page.nodes[parent]
                    .children
                    .iter()
                    .filter(|&&c| page.nodes[c].is("LI"))
                    .position(|&c| c == li_node)?;
                let n = start + k as i64;
                match kind {
                    "lower-alpha" | "lower-latin" => format!("{}.", (b'a' + ((n - 1) % 26) as u8) as char),
                    "upper-alpha" | "upper-latin" => format!("{}.", (b'A' + ((n - 1) % 26) as u8) as char),
                    _ => format!("{n}."),
                }
            }
        };
        let b = page.layouts[ml].bounds;
        if b.w <= 0.0 || b.h <= 0.0 {
            return None;
        }
        let mut t = self.text_data(ml);
        t.characters = text;
        t.resize = TextResize::AutoWidth;
        t.align = TextAlign::Left;
        let lh = t.line_height_px(t.font_size).unwrap_or(b.h);
        t.line_height = Some(TextLength::Px(lh));
        let mut n = BNode::new(BKind::Text, t.characters.clone(), Rect::new(b.x, b.y + (b.h - lh) / 2.0, b.w, lh));
        n.fills = vec![Paint::solid(self.text_color(ml))];
        n.order = self.order_key(ml);
        n.dom = Some(m);
        n.text = Some(t);
        Some(n)
    }

    /// What a form control shows: its value, else its placeholder.
    pub(super) fn form_value(&mut self, i: usize, li: usize) -> Option<BNode> {
        let n = &self.page.nodes[i];
        let (text, placeholder) = match n.input_value.as_deref().filter(|v| !v.is_empty()) {
            Some(v) => (v.to_string(), false),
            None => (n.attr("placeholder")?.to_string(), true),
        };
        if matches!(n.attr("type"), Some("hidden" | "checkbox" | "radio" | "range" | "color" | "file")) {
            return None;
        }
        let b = self.page.layouts[li].bounds;
        let pad = |s: &str| css::px(self.st(li, &format!("padding-{s}"))).unwrap_or(0.0);
        let mut t = self.text_data(li);
        t.characters = text;
        t.resize = TextResize::AutoWidth;
        let lh = t.line_height_px(t.font_size).unwrap_or(t.font_size * 1.2);
        t.line_height = Some(TextLength::Px(lh));
        let y = b.y + (b.h - lh) / 2.0;
        let mut node =
            BNode::new(BKind::Text, text_name(&t.characters), Rect::new(b.x + pad("left") + 1.0, y, b.w, lh));
        let mut color = self.text_color(li);
        if placeholder {
            color.a *= 0.55;
        }
        node.fills = vec![Paint::solid(color)];
        node.order = self.order_key(li);
        node.text = Some(t);
        Some(node)
    }
}

/// Where to put a text layer so its first baseline lands where Chrome drew it: Chrome's glyph
/// box starts a rounded ascent above the baseline. The baseline stays fractional, as in Chrome:
/// vangogh-render keeps a set line height's baselines exact and the device rounds each line's, as
/// Chrome's raster does (rounding the first here would put later lines a pixel off).
pub(super) fn baseline_y(t: &TextData, width: Option<f64>, glyph_top: f64) -> Option<f64> {
    let tb = std::time::Instant::now();
    let r = baseline_y_inner(t, width, glyph_top);
    PROF.with(|p| p.borrow_mut().1 += tb.elapsed().as_secs_f64());
    r
}

fn baseline_y_inner(t: &TextData, width: Option<f64>, glyph_top: f64) -> Option<f64> {
    let first = t.runs.first().filter(|r| r.start == 0).map(|r| &r.style);
    let r = t.resolve(first);
    let ascent = crate::fonts::ascent(r.font_family, r.font_weight, r.italic, r.font_size)?;
    let chrome = glyph_top + ascent.round();
    let (_, _, vangogh, _) = vangogh_render::text_metrics(t, width);
    Some(chrome - vangogh?)
}

fn round64(v: f64) -> f64 {
    (v * 64.0).round() / 64.0
}

/// Chrome's lines from a block's fragments (in DOM order, so lines come in order).
fn group_lines(boxes: &[(Rect, usize, usize)], chars: &[u16]) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![];
    for &(r, start, end) in boxes {
        let end = end.min(chars.len());
        // The last drawn character (fragments can end with a space).
        let mut last = end.saturating_sub(1);
        while last > start && (chars[last] == b' ' as u16 || chars[last] == b'\n' as u16) {
            last -= 1;
        }
        let new_line = match lines.last() {
            None => true,
            Some(l) => r.y + r.h / 2.0 > l.bottom && r.y >= l.top + 1.0,
        };
        if new_line {
            lines.push(Line {
                first_box_top: r.y,
                first: start,
                last,
                top: r.y,
                bottom: r.y + r.h,
                left: r.x,
                right: r.x + r.w,
            });
        } else {
            let l = lines.last_mut().unwrap();
            l.first = l.first.min(start);
            l.last = l.last.max(last);
            l.top = l.top.min(r.y);
            l.bottom = l.bottom.max(r.y + r.h);
            l.left = l.left.min(r.x);
            l.right = l.right.max(r.x + r.w);
        }
    }
    lines
}

/// Whether Skia breaks `t` (laid out `width` wide) into the same lines as Chrome, at the same
/// heights.
fn verify_lines(t: &TextData, width: f64, lines: &[Line], content: Rect, display: &str) -> bool {
    use vangogh_render::skia_safe;
    let black = |_: Option<&[Paint]>| {
        let mut p = skia_safe::Paint::default();
        p.set_color(skia_safe::Color::BLACK);
        Some(p)
    };
    let layout = vangogh_render::layout_text(t, width as f32, f32::MAX, &black);
    if t.resize == TextResize::AutoWidth {
        // Auto width: it must fit on one line no wider than Chrome's (+1 px).
        return lines.len() == 1 && (layout.width as f64) <= width + 1.0;
    }
    let y_of = |i: usize| -> Option<f32> { layout.range_rects(t, f32::MAX, i, i + 1).first().map(|r| r.top) };
    let mut prev_bottom: Option<f32> = None;
    let mut tops = vec![];
    for l in lines {
        let (Some(a), Some(b)) = (y_of(l.first), y_of(l.last)) else { return false };
        if (a - b).abs() > 1.0 {
            return false; // Skia wrapped inside Chrome's line
        }
        if let Some(p) = prev_bottom
            && a <= p + 0.5
        {
            return false; // Skia kept two of Chrome's lines together
        }
        prev_bottom = Some(b);
        tops.push(a as f64);
    }
    // Line spacing: each line where Chrome put it (relative to the first), within 1 px.
    for (k, l) in lines.iter().enumerate() {
        let chrome = l.top - lines[0].top;
        let skia = tops[k] - tops[0];
        if (chrome - skia).abs() > 1.0 {
            return false;
        }
    }
    // Block height (a block of only this text is exactly its lines).
    if is_block_container(display) {
        let lh = layout.height as f64;
        if (lh - content.h).abs() > 1.0 && lines.len() > 1 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_group_by_row() {
        let chars: Vec<u16> = "hello world again".encode_utf16().collect();
        let b = |x: f64, y: f64, s: usize, n: usize| (Rect::new(x, y, 50.0, 20.0), s, s + n);
        let lines = group_lines(&[b(0.0, 0.0, 0, 6), b(50.0, 2.0, 6, 6), b(0.0, 30.0, 12, 5)], &chars);
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].first, lines[0].last), (0, 10));
        assert_eq!((lines[1].first, lines[1].last), (12, 16));
    }
}
