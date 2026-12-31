//! Shared authorization for design and dedicated research calls. Only the
//! host can establish whether a revision belongs to the selected project.
use super::{ASSET_SOURCE, LIST_NOTES, Phase, READ_NOTE, SAVE, SAVE_DESIGN_NOTE, SAVE_WORKING_NOTE, Spent, ToolDef};
use crate::agent::{RunConfig, can_save_note};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetSource {
    pub id: String,
    pub hash: String,
    pub origin: String,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub license: String,
}

pub(crate) fn asset_source_def() -> ToolDef {
    ToolDef {
        name: ASSET_SOURCE.into(),
        description: "Credit a newly saved reference from find_project_assets. Use its public source URL or 'generated' for generated work. Omit unknown credits. Do not infer licenses. Existing credits stay intact. No network access. Canvas undo keeps this metadata.".into(),
        input_schema: json!({
            "type":"object",
            "properties":{
                "id":{"type":"string"},"hash":{"type":"string"},"origin":{"type":"string"},
                "attribution":{"type":"string"},"license":{"type":"string"}
            },
            "required":["id","hash","origin"],"additionalProperties":false
        }),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetReference {
    pub id: String,
    pub hash: String,
}

pub(super) fn references(input: &Value) -> Result<Vec<AssetReference>, String> {
    let Some(raw) = input.get("assets") else { return Ok(vec![]) };
    let items = raw.as_array().filter(|v| v.len() <= 32).ok_or("Provide up to 32 project asset references")?;
    items
        .iter()
        .map(|item| {
            let asset: AssetReference =
                serde_json::from_value(item.clone()).map_err(|_| "Expected an asset id and hash")?;
            if asset.id.len() != 26
                || asset.id.parse::<ulid::Ulid>().is_err()
                || !vangogh_schema::is_blob_hash(&asset.hash)
            {
                return Err("Copy the separate id and hash from save_reference or find_project_assets. Omit asset: and @hash from id.".into());
            }
            Ok(asset)
        })
        .collect()
}

pub(crate) async fn invoke(cfg: &RunConfig, spent: &mut Spent, name: &str, input: &Value) -> Result<String, String> {
    if matches!(name, ASSET_SOURCE | super::SAVE_REFERENCE) {
        cfg.authorize_project().await?;
        let permitted = cfg.research.as_ref().map_or_else(|| can_save_note(cfg), |r| r.phase == Phase::Research);
        let assets = cfg.assets.as_ref().filter(|_| permitted).ok_or("This run cannot record asset sources")?;
        if name == super::SAVE_REFERENCE {
            return assets.save_reference(super::TextReference::parse(input)?).await;
        }
        let credit: AssetSource =
            serde_json::from_value(input.clone()).map_err(|_| "Expected asset id, hash and origin")?;
        if credit.origin.trim().is_empty() || !vangogh_schema::is_blob_hash(&credit.hash) {
            return Err("Use a generated or public source and an exact revision from find_project_assets".into());
        }
        return assets.record_source(credit).await;
    }
    if matches!(name, SAVE | SAVE_DESIGN_NOTE) {
        let pins = references(input)?;
        if !pins.is_empty() {
            let assets = cfg.assets.as_ref().ok_or("Project assets are unavailable in this run")?;
            assets.verify(pins).await?;
        }
    }
    // A model turn can outlive the folder it started in. This includes
    // the implicit project-relative paths of both research and working notes.
    cfg.authorize_project().await?;
    // Resolve explicit relative targets once. Free-form notes remain
    // project-wide; neither a selection nor a file silently scopes them.
    let mut resolved;
    let input = if matches!(name, SAVE | SAVE_DESIGN_NOTE)
        && let Some(lib) = cfg.library.as_ref().filter(|lib| !lib.file_id.is_empty())
        && input["appliesTo"].is_array()
    {
        resolved = input.clone();
        for item in resolved["appliesTo"].as_array_mut().into_iter().flatten() {
            if let Some(raw) = item.as_str().map(str::trim)
                && let Some(ids) = raw.strip_prefix("Layers ")
                && ids.split(',').all(|s| s.trim().parse::<vangogh_schema::NodeId>().is_ok())
            {
                *item = json!(format!("File {} · {raw}", lib.file_id));
            }
        }
        &resolved
    } else {
        input
    };
    if let Some(research) = &cfg.research {
        let (ok, result) = super::call(research, spent, name, input).await;
        return if ok { Ok(result) } else { Err(result) };
    }
    let lib = cfg.library.as_ref().ok_or("This run has no project library")?;
    match name {
        READ_NOTE | LIST_NOTES => super::index::lookup(&lib.dir, name, input).await,
        SAVE_DESIGN_NOTE if can_save_note(cfg) => super::save_design_note(lib, spent, input),
        SAVE_WORKING_NOTE if can_save_note(cfg) => {
            let meta = lib.dir.parent().ok_or("Working notes need a project")?;
            let runtime = cfg.runtime_name.as_deref().ok_or("Working notes need an identified runtime")?;
            super::working::save_working_note(meta, &lib.thread, runtime, lib.note_scope.as_deref(), input)
        }
        SAVE_DESIGN_NOTE | SAVE_WORKING_NOTE => Err("This skill does not save notes".into()),
        _ => Err(format!("{name} is only available in research runs")),
    }
}
