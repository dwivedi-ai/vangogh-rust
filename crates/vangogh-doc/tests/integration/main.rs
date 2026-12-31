mod bulk;
mod constraints;
mod design_system;
mod grid_geometry;
mod instances;
mod layout_cache;
mod layout_passes;
mod optional_paths;
mod screens;
mod variables;

/// What a fresh layout of every auto-layout frame changes: nothing when stored geometry is current.
fn fresh_layout(doc: &vangogh_doc::Doc) -> Vec<vangogh_doc::Op> {
    let all: Vec<_> = doc.document().nodes.values().filter(|n| n.auto_layout.is_some()).map(|n| n.id).collect();
    vangogh_doc::layout::layout_ops(doc, &all)
}
