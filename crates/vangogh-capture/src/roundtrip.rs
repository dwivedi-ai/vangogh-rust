//! Spike 2's round-trip oracle: random vanGogh auto-layout trees → `vangogh_layout::css::to_html`
//! (vanGogh's own CSS mapping) → headless Chrome → capture → import → the same auto layout.
//!
//! Generated trees stay inside what the CSS mapping expresses exactly (the deviations table in
//! `crates/vangogh-layout/README.md`): no Fill on an axis the parent hugs, no negative gaps,
//! leaves are fixed-size boxes. Each tree is compared by meaning, not by spelling: alignment
//! where there is free space, a gap where there are two children.

use crate::autolayout;
use crate::build::{BKind, BNode, Builder, Options};
use crate::snapshot::Page;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use vangogh_geometry::{Affine, Size};
use vangogh_layout as bl;
use vangogh_schema::{
    AutoLayout, CrossAlign, FractionalIndex, GridTrack, GridTracks, LayoutItem, LayoutMode, MainAlign, Node, NodeId,
    NodeKind, Padding, Sizing,
};

/// A generated tree.
#[derive(Debug, Clone)]
pub struct GNode {
    pub id: u64,
    pub node: Node,
    pub children: Vec<GNode>,
}

/// A small deterministic generator (xorshift64*), so a failing case is reproducible by seed.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn range(&mut self, lo: i64, hi: i64) -> f64 {
        (lo + self.below((hi - lo + 1) as u64) as i64) as f64
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 * 1.0 < p
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}

struct Gen<'a> {
    rng: &'a mut Rng,
    next_id: u64,
}

impl Gen<'_> {
    fn node(&mut self, kind: NodeKind, w: f64, h: f64) -> (u64, Node) {
        self.next_id += 1;
        let id = self.next_id;
        let mut n = Node::new(NodeId::new(9, id as u32), kind, Some(NodeId::new(0, 1)), FractionalIndex::first(), "g");
        n.size = Size::new(w, h);
        n.transform = Affine::IDENTITY;
        (id, n)
    }

    /// A container whose own sizing on each axis is `own` (Fixed or Hug).
    fn container(&mut self, depth: u32, own: (Sizing, Sizing)) -> GNode {
        let grid = depth == 0 && self.rng.chance(0.2);
        let (w, h) = (self.rng.range(160, 520), self.rng.range(120, 360));
        let (id, mut n) = self.node(NodeKind::Frame, w, h);
        let mode = if grid {
            LayoutMode::Grid
        } else if self.rng.chance(0.5) {
            LayoutMode::Horizontal
        } else {
            LayoutMode::Vertical
        };
        let horizontal = mode == LayoutMode::Horizontal;
        let main_own = if horizontal { own.0 } else { own.1 };
        let cross_own = if horizontal { own.1 } else { own.0 };
        let wrap = horizontal && main_own == Sizing::Fixed && self.rng.chance(0.2);
        let mut al = AutoLayout {
            mode,
            wrap,
            gap: self.rng.range(0, 24),
            cross_gap: if wrap { self.rng.range(0, 16) } else { 0.0 },
            padding: Padding {
                top: self.rng.range(0, 24),
                right: self.rng.range(0, 24),
                bottom: self.rng.range(0, 24),
                left: self.rng.range(0, 24),
            },
            main_align: self.rng.pick(&[MainAlign::Start, MainAlign::Center, MainAlign::End, MainAlign::SpaceBetween]),
            cross_align: self.rng.pick(&[CrossAlign::Start, CrossAlign::Center, CrossAlign::End]),
            ..Default::default()
        };
        if grid {
            let cols = 1 + self.rng.below(3) as usize;
            let columns: Vec<GridTrack> = (0..cols)
                .map(|_| match self.rng.below(3) {
                    0 => GridTrack::Fixed { size: self.rng.range(40, 140) },
                    1 if own.0 == Sizing::Fixed => GridTrack::Fr { fr: self.rng.range(1, 3) },
                    _ => GridTrack::Hug,
                })
                .collect();
            al.main_align = MainAlign::Start;
            al.grid = Some(GridTracks {
                columns,
                rows: vec![],
                column_gap: self.rng.range(0, 16),
                row_gap: self.rng.range(0, 16),
            });
        }
        n.auto_layout = Some(al.clone());
        let count = 1 + self.rng.below(if grid { 6 } else { 4 }) as usize;
        let mut children = vec![];
        for _ in 0..count {
            let leaf = depth >= 2 || self.rng.chance(0.6);
            let mut item = LayoutItem::default();
            let child = if grid {
                // Grid items: fixed boxes, aligned in their cell.
                let (w, h) = (self.rng.range(10, 60), self.rng.range(10, 60));
                let (cid, cn) = self.node(NodeKind::Rectangle, w, h);
                item.justify_self = Some(self.rng.pick(&[CrossAlign::Start, CrossAlign::Center, CrossAlign::End]));
                item.align_self = Some(self.rng.pick(&[CrossAlign::Start, CrossAlign::Center, CrossAlign::End]));
                GNode { id: cid, node: cn, children: vec![] }
            } else if leaf {
                let (w, h) = (self.rng.range(8, 90), self.rng.range(8, 70));
                let (cid, cn) = self.node(NodeKind::Rectangle, w, h);
                // Fill only on an axis the container doesn't hug (and not with wrap).
                let main_fill = main_own == Sizing::Fixed && !wrap && self.rng.chance(0.3);
                let cross_fill = cross_own == Sizing::Fixed && !wrap && self.rng.chance(0.3);
                let (fh, fv) = if horizontal { (main_fill, cross_fill) } else { (cross_fill, main_fill) };
                item.sizing_h = if fh { Sizing::Fill } else { Sizing::Fixed };
                item.sizing_v = if fv { Sizing::Fill } else { Sizing::Fixed };
                if !fh && !fv && self.rng.chance(0.3) {
                    item.align_self = Some(self.rng.pick(&[CrossAlign::Start, CrossAlign::Center, CrossAlign::End]));
                }
                GNode { id: cid, node: cn, children: vec![] }
            } else {
                let mut sub_own = (
                    if self.rng.chance(0.5) { Sizing::Hug } else { Sizing::Fixed },
                    if self.rng.chance(0.5) { Sizing::Hug } else { Sizing::Fixed },
                );
                if wrap {
                    sub_own = (Sizing::Fixed, Sizing::Fixed);
                }
                let g = self.container(depth + 1, sub_own);
                item.sizing_h = sub_own.0;
                item.sizing_v = sub_own.1;
                g
            };
            let mut child = child;
            child.node.layout = Some(item);
            children.push(child);
        }
        n.layout = Some(LayoutItem { sizing_h: own.0, sizing_v: own.1, ..Default::default() });
        GNode { id, node: n, children }
    }
}

/// A random tree (its root is a fixed-size or hugging auto-layout frame).
pub fn generate(rng: &mut Rng) -> GNode {
    let own = (
        if rng.chance(0.7) { Sizing::Fixed } else { Sizing::Hug },
        if rng.chance(0.7) { Sizing::Fixed } else { Sizing::Hug },
    );
    let mut g = Gen { rng, next_id: 0 };
    g.container(0, own)
}

fn layout_node(g: &GNode, base: u64) -> bl::LayoutNode {
    bl::LayoutNode::new(base + g.id, vangogh_doc::layout::layout_style(&g.node))
        .with_children(g.children.iter().map(|c| layout_node(c, base)).collect())
}

/// The page for `trees`: each under its own positioned box, stacked; ids are `case * 1000 + n`.
pub fn page_html(trees: &[(u64, GNode)]) -> String {
    let mut body = String::new();
    for (case, g) in trees {
        let mut t = bl::LayoutTree::new(layout_node(g, case * 1000)).expect("valid tree");
        t.compute();
        let root = t.root();
        let l = t.layout(root).copied().expect("laid out");
        let _ = write!(
            body,
            "<div style=\"position:relative;width:{}px;height:{}px;margin:0 0 16px 0\">{}</div>",
            l.width.ceil(),
            l.height.ceil(),
            bl::css::to_html(&t, root)
        );
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>body{{margin:8px}}\
         [data-layout-id]{{background:rgba(0,0,0,0.06)}}</style></head><body>{body}</body></html>"
    )
}

/// Write `pages` pages of `per_page` cases each; returns the trees by case number.
pub fn write_pages(dir: &Path, seed: u64, pages: usize, per_page: usize) -> std::io::Result<HashMap<u64, GNode>> {
    std::fs::create_dir_all(dir)?;
    let mut rng = Rng::new(seed);
    let mut all = HashMap::new();
    for p in 0..pages {
        let trees: Vec<(u64, GNode)> =
            (0..per_page).map(|k| ((p * per_page + k) as u64 + 1, generate(&mut rng))).collect();
        std::fs::write(dir.join(format!("p{p:03}.html")), page_html(&trees))?;
        all.extend(trees);
    }
    Ok(all)
}

/// The outcome of comparing one case.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CaseResult {
    pub case: u64,
    pub ok: bool,
    pub problems: Vec<String>,
}

fn layout_id(page: &Page, b: &BNode) -> Option<u64> {
    b.dom.and_then(|d| page.nodes[d].attr("data-layout-id")).and_then(|v| v.parse().ok())
}

fn index_tree<'a>(page: &Page, b: &'a BNode, out: &mut HashMap<u64, &'a BNode>) {
    if let Some(id) = layout_id(page, b) {
        out.insert(id, b);
    }
    for c in &b.children {
        index_tree(page, c, out);
    }
}

fn eff_align(item: Option<&LayoutItem>, parent: &AutoLayout) -> CrossAlign {
    item.and_then(|i| i.align_self).unwrap_or(parent.cross_align)
}

/// Compare a generated container with what came back; `problems` collects the differences.
fn compare(page: &Page, g: &GNode, got: &BNode, base: u64, problems: &mut Vec<String>) {
    let want = g.node.auto_layout.as_ref().expect("generated containers have auto layout");
    let Some(have) = got.auto_layout.as_ref() else {
        problems.push(format!("#{}: no auto layout", g.id));
        return;
    };
    let near = |a: f64, b: f64| (a - b).abs() <= 0.5;
    if want.mode != have.mode {
        problems.push(format!("#{}: mode {:?} → {:?}", g.id, want.mode, have.mode));
        return;
    }
    if want.wrap != have.wrap {
        problems.push(format!("#{}: wrap {} → {}", g.id, want.wrap, have.wrap));
    }
    let horizontal = want.mode == LayoutMode::Horizontal;
    // Children in flow (inference may only have reordered nothing here).
    let kids: Vec<&BNode> = got.children.iter().filter(|c| c.kind != BKind::Text).collect();
    if kids.len() != g.children.len() {
        problems.push(format!("#{}: {} children → {}", g.id, g.children.len(), kids.len()));
        return;
    }
    let p = |pd: &Padding| pd.values();
    if want.mode == LayoutMode::Grid {
        let (wg, hg) = (want.grid.as_ref().unwrap(), have.grid.as_ref());
        match hg {
            None => problems.push(format!("#{}: grid tracks missing", g.id)),
            Some(hg) => {
                if wg.columns != hg.columns {
                    problems.push(format!("#{}: columns {:?} → {:?}", g.id, wg.columns, hg.columns));
                }
                if !near(wg.column_gap, hg.column_gap) || !near(wg.row_gap, hg.row_gap) {
                    problems.push(format!("#{}: grid gaps", g.id));
                }
            }
        }
        if p(&want.padding).iter().zip(p(&have.padding)).any(|(a, b)| !near(*a, b)) {
            problems.push(format!("#{}: padding {:?} → {:?}", g.id, want.padding, have.padding));
        }
    } else {
        let own = g.node.layout.unwrap_or_default();
        let main_hug = if horizontal { own.sizing_h } else { own.sizing_v } == Sizing::Hug;
        let any_fill_main = g.children.iter().any(|c| {
            let it = c.node.layout.unwrap_or_default();
            (if horizontal { it.sizing_h } else { it.sizing_v }) == Sizing::Fill
        });
        // Main alignment matters only with free space and (for space-between) two children.
        let free_main = !main_hug && !any_fill_main;
        let norm = |m: MainAlign, n: usize| if m == MainAlign::SpaceBetween && n < 2 { MainAlign::Start } else { m };
        if free_main && norm(want.main_align, kids.len()) != norm(have.main_align, kids.len()) {
            problems.push(format!("#{}: main align {:?} → {:?}", g.id, want.main_align, have.main_align));
        }
        if kids.len() >= 2 && !(free_main && want.main_align == MainAlign::SpaceBetween) && !near(want.gap, have.gap) {
            problems.push(format!("#{}: gap {} → {}", g.id, want.gap, have.gap));
        }
        // Padding: the cross sides, and the main sides that position content.
        let (ws, hs) = (p(&want.padding), p(&have.padding)); // top right bottom left
        let main_sides: [usize; 2] = if horizontal { [3, 1] } else { [0, 2] };
        let cross_sides: [usize; 2] = if horizontal { [0, 2] } else { [3, 1] };
        for s in cross_sides {
            if !near(ws[s], hs[s]) {
                problems.push(format!("#{}: padding {:?} → {:?}", g.id, want.padding, have.padding));
            }
        }
        let start_matters =
            !free_main || matches!(norm(want.main_align, kids.len()), MainAlign::Start | MainAlign::SpaceBetween);
        if start_matters && !near(ws[main_sides[0]], hs[main_sides[0]]) {
            problems.push(format!("#{}: main start padding {} → {}", g.id, ws[main_sides[0]], hs[main_sides[0]]));
        }
    }
    for (c, k) in g.children.iter().zip(&kids) {
        if layout_id(page, k) != Some(base + c.id) {
            problems.push(format!("#{}: child order differs", g.id));
            return;
        }
        let wi = c.node.layout.unwrap_or_default();
        let hi = k.item.unwrap_or_default();
        if (wi.sizing_h, wi.sizing_v) != (hi.sizing_h, hi.sizing_v) {
            problems.push(format!(
                "#{}: sizing {:?} → {:?}",
                c.id,
                (wi.sizing_h, wi.sizing_v),
                (hi.sizing_h, hi.sizing_v)
            ));
        }
        if want.mode == LayoutMode::Grid {
            if wi.justify_self != hi.justify_self || wi.align_self != hi.align_self {
                problems.push(format!(
                    "#{}: cell alignment {:?} → {:?}",
                    c.id,
                    (wi.justify_self, wi.align_self),
                    (hi.justify_self, hi.align_self)
                ));
            }
        } else {
            let cross_fill = if horizontal { wi.sizing_v } else { wi.sizing_h } == Sizing::Fill;
            let free_cross = {
                let own = g.node.layout.unwrap_or_default();
                (if horizontal { own.sizing_v } else { own.sizing_h }) != Sizing::Hug || kids.len() > 1
            };
            if !cross_fill && free_cross && eff_align(Some(&wi), want) != eff_align(Some(&hi), have) {
                // Equal when the child already spans the container's inner cross size.
                let r = &k.rect;
                let (inner, size) = if horizontal {
                    (got.rect.h - have.padding.top - have.padding.bottom, r.h)
                } else {
                    (got.rect.w - have.padding.left - have.padding.right, r.w)
                };
                if size < inner - 0.5 {
                    problems.push(format!(
                        "#{}: cross align {:?} → {:?}",
                        c.id,
                        eff_align(Some(&wi), want),
                        eff_align(Some(&hi), have)
                    ));
                }
            }
        }
        if !c.children.is_empty() {
            compare(page, c, k, base, problems);
        }
    }
}

/// Import one captured page of cases and compare every tree with what generated it.
pub fn check_page(page: &Page, trees: &HashMap<u64, GNode>) -> Vec<CaseResult> {
    let mut assets = crate::assets::Assets::new(std::env::temp_dir());
    let fonts = crate::fonts::FontResolver::default();
    let mut b = Builder::new(page, &mut assets, &fonts, Options { keep_structure: true, paragraphs: true });
    let mut screen = b.screen();
    autolayout::infer(page, &mut screen);
    let mut by_id = HashMap::new();
    index_tree(page, &screen, &mut by_id);
    let mut out = vec![];
    let mut cases: Vec<u64> = by_id.keys().filter(|id| *id % 1000 == 1).map(|id| id / 1000).collect();
    cases.sort();
    for case in cases {
        let Some(g) = trees.get(&case) else { continue };
        let base = case * 1000;
        let mut problems = vec![];
        match by_id.get(&(base + g.id)) {
            Some(got) => compare(page, g, got, base, &mut problems),
            None => problems.push("root not found".into()),
        }
        out.push(CaseResult { case, ok: problems.is_empty(), problems });
    }
    out
}

/// What a round-trip run found.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub ok: usize,
    pub total: usize,
    pub pages: usize,
    pub capture_s: f64,
    pub total_s: f64,
    pub kinds: std::collections::BTreeMap<String, usize>,
}

/// Generate `cases` trees (`per_page` per page, from `seed`), capture them with the driver in
/// `dir`, import and compare. Failures go to `dir/failures.json`. `only`: just these cases.
pub fn run(
    cases: usize,
    per_page: usize,
    seed: u64,
    dir: &Path,
    workers: usize,
    only: &[u64],
) -> anyhow::Result<RunSummary> {
    let t0 = std::time::Instant::now();
    let pages_dir = dir.join("pages");
    let _ = std::fs::remove_dir_all(dir);
    let pages = cases.div_ceil(per_page.max(1));
    let mut trees = write_pages(&pages_dir, seed, pages, per_page)?;
    if !only.is_empty() {
        let _ = std::fs::remove_dir_all(&pages_dir);
        std::fs::create_dir_all(&pages_dir)?;
        let picked: Vec<(u64, GNode)> = only.iter().filter_map(|c| trees.get(c).map(|g| (*c, g.clone()))).collect();
        std::fs::write(pages_dir.join("only.html"), page_html(&picked))?;
        trees.retain(|k, _| only.contains(k));
    }
    let cap = dir.join("capture");
    let status = std::process::Command::new("node")
        .arg(crate::driver_path())
        .args(["pages", "--widths", "1200", "--workers", &workers.to_string()])
        .arg("--dir")
        .arg(&pages_dir)
        .arg("--out")
        .arg(&cap)
        .status()?;
    anyhow::ensure!(status.success(), "capture failed");
    let capture_s = t0.elapsed().as_secs_f64();
    crate::project::install_text_measurer();
    let manifest = crate::project::read_manifest(&cap)?;
    let mut results = vec![];
    for r in &manifest.routes {
        for c in &r.captures {
            let page = Page::parse(&std::fs::read_to_string(cap.join(&c.file))?)?;
            results.extend(check_page(&page, &trees));
        }
    }
    let failures: Vec<&CaseResult> = results.iter().filter(|r| !r.ok).collect();
    let mut kinds = std::collections::BTreeMap::new();
    for f in &failures {
        for p in &f.problems {
            let k = p.split(": ").nth(1).unwrap_or(p).split(' ').take(2).collect::<Vec<_>>().join(" ");
            *kinds.entry(k).or_default() += 1;
        }
    }
    std::fs::write(dir.join("failures.json"), serde_json::to_vec_pretty(&failures)?)?;
    Ok(RunSummary {
        ok: results.len() - failures.len(),
        total: results.len(),
        pages,
        capture_s,
        total_s: t0.elapsed().as_secs_f64(),
        kinds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_is_deterministic_and_valid() {
        let a = generate(&mut Rng::new(7));
        let b = generate(&mut Rng::new(7));
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        for seed in 0..200 {
            let g = generate(&mut Rng::new(seed));
            let html = page_html(&[(1, g)]);
            assert!(html.contains("data-layout-id=\"1001\""), "{seed}");
        }
    }
}
