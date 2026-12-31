//! Images (P3.4): an image is a rectangle with an image fill (Figma's model), its pixels in the
//! project's blob store. `image.place` creates one sized to the picture.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{Node, NodeId, NodeKind, Paint};

pub fn register(r: &mut Registry) {
    r.register(
        "image.place",
        "Place image",
        "Place an image that is already in the project's blob store (by its SHA-256 `hash` and natural size) as a \
         rectangle with an image fill. Defaults to the image's natural size at (x, y). Several images at once \
         (`items`, each with its own hash, size, name and position) are one step.",
        place,
    );
}

/// One picture to place.
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlaceItem {
    /// Layer name (e.g. the file name). Defaults to "Image N".
    name: Option<String>,
    /// Blob id: SHA-256 of the image file, as returned by the upload.
    hash: String,
    /// Natural width and height of the image (px).
    width: u32,
    height: u32,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    /// Layer size (defaults to the natural size).
    w: Option<f64>,
    h: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Place {
    /// Parent page, frame or group. Defaults to the first page.
    parent: Option<NodeId>,
    /// Layer name (e.g. the file name). Defaults to "Image N".
    name: Option<String>,
    /// Blob id: SHA-256 of the image file, as returned by the upload.
    hash: Option<String>,
    /// Natural width and height of the image (px).
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    /// Layer size (defaults to the natural size).
    w: Option<f64>,
    h: Option<f64>,
    /// Several images instead of one (W23: dropping N files is one undo step), bottom to top.
    items: Option<Vec<PlaceItem>>,
}

/// Most images one `image.place` places.
const MAX_PLACE_ITEMS: usize = 100;

fn place(ctx: &mut CommandCtx, a: Place) -> CommandResult {
    let items = match (a.items, a.hash, a.width, a.height) {
        (Some(items), None, None, None) if a.name.is_none() && a.w.is_none() && a.h.is_none() => items,
        (None, Some(hash), Some(width), Some(height)) => {
            vec![PlaceItem { name: a.name, hash, width, height, x: a.x, y: a.y, w: a.w, h: a.h }]
        }
        _ => {
            return Err(CommandError::invalid(
                "give one image (`hash`, `width`, `height`) or several as `items` — not both",
            ));
        }
    };
    if items.is_empty() || items.len() > MAX_PLACE_ITEMS {
        return Err(CommandError::invalid(format!("place 1–{MAX_PLACE_ITEMS} images at a time")));
    }
    let parent = parent_for(ctx, a.parent, NodeKind::Rectangle)?;
    let last = ctx.doc.children(parent).last().and_then(|c| ctx.doc.get(*c)).map(|c| c.index.clone());
    let indexes = vangogh_schema::FractionalIndex::n_between(last.as_ref(), None, items.len());
    let (mut ops, mut select, mut warnings) = (vec![], vec![], vec![]);
    let mut names = vec![];
    for (item, index) in items.into_iter().zip(indexes) {
        check_finite("x", item.x)?;
        check_finite("y", item.y)?;
        let paint = Paint::image(item.hash.clone(), item.width, item.height);
        if !paint.is_valid() {
            return Err(CommandError::invalid(format!(
                "invalid image: hash must be a 64-character SHA-256 and the size 1–{} px",
                vangogh_schema::MAX_IMAGE_SIDE
            )));
        }
        let (w, h) = (item.w.unwrap_or(item.width as f64), item.h.unwrap_or(item.height as f64));
        check_size(w, h)?;
        let id = ctx.ids.next_id();
        // Default names count up across the batch too ("Image 1", "Image 2").
        let name = item.name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| {
            let taken = |n: &String| {
                names.contains(n)
                    || ctx.doc.children(parent).iter().any(|c| ctx.doc.get(*c).is_some_and(|c| &c.name == n))
            };
            (1..).map(|i| format!("Image {i}")).find(|n| !taken(n)).expect("infinite range")
        });
        names.push(name.clone());
        let mut n = Node::new(id, NodeKind::Rectangle, Some(parent), index, name);
        n.transform = Affine::translate(item.x, item.y);
        n.size = Size::new(w, h);
        n.fills = vec![paint];
        ops.push(create_layer(ctx.doc, n, &mut warnings));
        select.push(id);
    }
    Ok(CommandOutput { warnings, ..CommandOutput::ops(ops).select(select) })
}

#[cfg(test)]
mod tests {
    use crate::Registry;
    use serde_json::json;
    use vangogh_doc::{Actor, Doc, IdGen};

    #[test]
    fn several_images_are_one_step_in_order() {
        let mut doc = Doc::new_with_page("P");
        let mut ids = IdGen::for_session(1, &doc);
        let reg = Registry::standard();
        let hash = |c: char| c.to_string().repeat(64);
        let (applied, sel) = reg
            .exec(
                &mut doc,
                &mut ids,
                Actor::System,
                "image.place",
                json!({"items": [
                    {"hash": hash('a'), "width": 10, "height": 20, "x": 5},
                    {"hash": hash('b'), "width": 30, "height": 40, "name": "Photo"},
                    {"hash": hash('c'), "width": 1, "height": 1},
                ]}),
            )
            .unwrap();
        let sel = sel.unwrap();
        assert_eq!(sel.len(), 3);
        let names: Vec<String> = sel.iter().map(|id| doc.get(*id).unwrap().name.clone()).collect();
        assert_eq!(names, ["Image 1", "Photo", "Image 2"]);
        let page = doc.pages()[0];
        assert_eq!(doc.children(page), &sel[..], "placed bottom to top in the order given");
        // One transaction: its inverse removes all three.
        doc.apply(vangogh_doc::Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
        assert!(doc.children(page).is_empty());
        let err = reg
            .exec(
                &mut doc,
                &mut ids,
                Actor::System,
                "image.place",
                json!({"hash": hash('a'), "width": 1, "height": 1, "items": []}),
            )
            .unwrap_err();
        assert_eq!(err.code, "invalid_args");
    }
}
