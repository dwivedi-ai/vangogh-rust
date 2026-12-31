//! Explicit project guidance. Neither the chat transcript nor a proposal
//! decision can create a standing preference.
mod projection;
pub(crate) use projection::{Initial, Reader, context};
pub(crate) mod working;
use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use crate::model::{new_id, now};
use crate::workspace::blocking;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::{fs, path::Path as Dir};
use vangogh_schema::NodeId;

#[derive(Default, Serialize, Deserialize)]
pub struct Guidance {
    brief: String,
    decisions: Vec<Decision>,
    /// Derived from active choices. Never persisted as an approval.
    #[serde(skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    conflicts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
}

impl Guidance {
    fn versioned(mut self) -> Self {
        self.conflicts.clear();
        self.revision = None;
        if !self.brief.is_empty() || !self.decisions.is_empty() {
            let data = serde_json::to_vec(&self).expect("project guidance serializes");
            self.revision = Some(vangogh_store::sha256_hex(&data));
        }
        let conflicts = competing(&self.decisions);
        self.conflicts =
            self.decisions.iter().filter(|d| conflicts.contains(d.id.as_str())).map(|d| d.id.clone()).collect();
        self
    }
}

/// A topic is a designer-supplied name for a single choice. Two different
/// answers at exactly the same scope need review. Never infer contradictions
/// from free prose or resolve them by silently taking the last writer.
fn competing(decisions: &[Decision]) -> HashSet<&str> {
    let mut groups = HashMap::new();
    for d in decisions.iter().filter(|d| !d.retired) {
        let c = &d.content;
        if let Some(topic) = &c.topic
            && let Some(mut target) = c.target()
        {
            if let Target::Layers { ids, .. } = &mut target {
                let ids = ids.to_mut();
                ids.sort_unstable();
                ids.dedup();
            }
            groups.entry((topic.to_lowercase(), target)).or_insert_with(Vec::new).push(d);
        }
    }
    groups
        .into_values()
        .filter(|group| group.iter().any(|d| d.content.text != group[0].content.text))
        .flatten()
        .map(|d| d.id.as_str())
        .collect()
}

/// The revision the editor showed, for a change that depends on it (an edit, a forget, the
/// brief): "empty" for a project with no guidance. Adding a decision needs none.
#[derive(Deserialize)]
pub struct Expected {
    revision: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    id: String,
    created_at: String,
    #[serde(flatten)]
    content: Content,
    supersedes: Option<String>,
    retired: bool,
}

#[derive(Serialize, Deserialize, PartialEq)]
pub struct Content {
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    topic: Option<String>,
    scope: Option<String>,
    reason: Option<String>,
    source: Option<String>,
    /// Older scopes include a short list. Large selections also retain
    /// the complete set, even if the compact label only lists a sample.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    layers: Vec<NodeId>,
}

#[derive(Deserialize)]
pub struct Remember {
    #[serde(flatten)]
    content: Content,
    supersedes: Option<String>,
}

#[derive(Deserialize)]
pub struct Brief {
    brief: String,
}

/// Parse the stored, editable labels in one place. Large selections
/// keep their full ID list on disk, independently of the short sample.
#[derive(PartialEq, Eq, Hash)]
enum Target<'a> {
    Project(&'a str),
    Thread(&'a str, &'a str),
    File(&'a str, &'a str),
    Layers { file: &'a str, detail: &'a str, ids: std::borrow::Cow<'a, [NodeId]> },
}

impl Content {
    fn validate(mut self, previous: Option<&Content>) -> ApiResult<Self> {
        self.text = self.text.trim().to_owned();
        // An omitted field in a wording-only edit preserves its target.
        // Explicit empty strings remove the topic or widen to the project.
        self.scope = self
            .scope
            .or_else(|| previous.and_then(|old| old.scope.clone()))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        self.topic = self
            .topic
            .or_else(|| previous.and_then(|old| old.topic.clone()))
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty());
        self.public_source();
        if self.text.is_empty()
            || [Some(&self.text), self.topic.as_ref(), self.scope.as_ref(), self.reason.as_ref(), self.source.as_ref()]
                .into_iter()
                .flatten()
                .any(|v| v.chars().count() > 2000)
        {
            return Err(ApiError::bad_request("Enter a decision. Each field can have up to 2,000 characters."));
        }
        // Allow clients that only edit the wording to preserve the exact
        // targets from the version being edited or superseded.
        if self.layers.is_empty()
            && let Some(old) = previous
            && !old.layers.is_empty()
            && old.scope.as_deref().unwrap_or_default().split(" · ").take(2).eq(self
                .scope
                .as_deref()
                .unwrap_or_default()
                .split(" · ")
                .take(2))
        {
            self.layers.clone_from(&old.layers);
        }
        if self.target().is_none() {
            return Err(ApiError::bad_request("Check the file, thread and layer IDs in this scope."));
        }
        Ok(self)
    }

    fn public_source(&mut self) {
        if let Some(source) = &mut self.source {
            *source = source
                .split(" · ")
                .map(|part| vangogh_ai::research::source_url(part).unwrap_or_else(|| part.to_owned()))
                .collect::<Vec<_>>()
                .join(" · ");
        }
    }

    /// Keep free-form descriptions. Reserved identity prefixes must never
    /// degrade to broader defaults when damaged in an old file or an edit.
    fn target(&self) -> Option<Target<'_>> {
        let scope = self.scope.as_deref().unwrap_or_default().trim();
        let (first, rest) = scope.split_once(" · ").unwrap_or((scope, ""));
        let plain = self.layers.is_empty();
        if let Some(thread) = first.strip_prefix("Thread ") {
            return (plain && crate::model::valid_id(thread)).then_some(Target::Thread(thread, rest));
        }
        let Some(file) = first.strip_prefix("File ") else {
            return (plain && !first.starts_with("Layers ")).then_some(Target::Project(scope));
        };
        if !crate::model::valid_id(file) {
            return None;
        }
        let Some(layers) = rest.strip_prefix("Layers ") else {
            return (plain && !rest.trim().starts_with("Layers")).then_some(Target::File(file, rest));
        };
        let (label, detail) = layers.split_once(" · ").unwrap_or((layers, ""));
        let parse = |list: &str| list.split(',').map(|s| s.trim().parse::<NodeId>().ok()).collect::<Option<Vec<_>>>();
        let ids = if plain {
            std::borrow::Cow::Owned(parse(label)?)
        } else {
            let (sample, more) = label.split_once(" and ")?;
            let count: usize = more.strip_suffix(" more")?.parse().ok()?;
            let shown = parse(sample)?;
            if !self.layers.starts_with(&shown) || self.layers.len() - shown.len() != count {
                return None;
            }
            std::borrow::Cow::Borrowed(self.layers.as_slice())
        };
        Some(Target::Layers { file, detail, ids })
    }
}

const MEMORY: &str = "memory/decisions.json";
const BRIEF: &str = "brief.md";

const MAX_MEMORY: u64 = 16 * 1024 * 1024;

fn optional(path: &Dir) -> ApiResult<Option<String>> {
    use std::io::Read;
    let file = match crate::metadata::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut text = String::new();
    file.take(MAX_MEMORY + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_MEMORY {
        return Err(ApiError::bad_request("Project guidance exceeds 16 MB."));
    }
    Ok(Some(text))
}

fn read(dir: &Dir) -> ApiResult<Guidance> {
    if [dir.to_owned(), dir.join("memory"), dir.join(BRIEF), dir.join(MEMORY)].iter().any(|p| p.is_symlink()) {
        return Err(ApiError::bad_request("Keep the brief and memory in the project without symbolic links."));
    }
    let brief = optional(&dir.join(BRIEF))?.unwrap_or_default();
    let mut decisions: Vec<Decision> = optional(&dir.join(MEMORY))?
        .map(|text| serde_json::from_str(&text))
        .transpose()
        .map_err(|e| ApiError::internal(format!("Check .vangogh/{MEMORY} before editing memory ({e}).")))?
        .unwrap_or_default();
    let mut ids = HashSet::new();
    for decision in &mut decisions {
        if !crate::model::valid_id(&decision.id) || !ids.insert(&decision.id) {
            return Err(ApiError::internal("Check project memory for duplicate or invalid decision IDs."));
        }
        if !decision.content.layers.is_empty() && decision.content.target().is_none() {
            return Err(ApiError::bad_request("Check the file and layers in this decision’s scope."));
        }
        decision.content.public_source();
    }
    Ok(Guidance { brief, decisions, ..Guidance::default() })
}

pub async fn get(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Guidance>> {
    let dir = app.ws.project_meta_dir(&id).await?;
    blocking(move || read(&dir).map(Guidance::versioned)).await.map(Json)
}

enum Change {
    Brief(String),
    Add(Remember),
    Edit(String, Content),
    Forget(String),
}

async fn change(app: AppState, id: String, expected: Expected, change: Change) -> ApiResult<Json<Guidance>> {
    let dir = app.ws.project_meta_dir(&id).await?;
    blocking(move || apply(&dir, expected, change)).await
}

fn apply(dir: &Dir, expected: Expected, change: Change) -> ApiResult<Json<Guidance>> {
    // Serialize read-modify-write across local tabs. Files are replaced atomically.
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|err| err.into_inner());
    // A new project can have a manifest and no hidden metadata yet. Create
    // only its own child directory, never a missing volume or project.
    if !dir.try_exists()? {
        fs::create_dir(dir)?;
    }
    let mut guidance = read(dir)?.versioned();
    let stale = || {
        ApiError::new(
            StatusCode::CONFLICT,
            "stale_guidance",
            "Project guidance changed elsewhere. Review the latest version before saving.",
        )
    };
    if let Some(expected) = expected.revision
        && expected != guidance.revision.as_deref().unwrap_or("empty")
    {
        return Err(stale());
    }
    let save = |path: &Dir, bytes: &[u8]| -> ApiResult<()> {
        if bytes.len() as u64 > MAX_MEMORY {
            return Err(ApiError::bad_request("Keep project guidance within 16 MB."));
        }
        let staged = vangogh_io::stage_existing(path, bytes)?;
        if read(dir)?.versioned().revision != guidance.revision {
            return Err(stale());
        }
        if path.try_exists()? {
            if path.symlink_metadata()?.permissions().readonly() {
                return Err(ApiError::new(StatusCode::FORBIDDEN, "read_only", "This guidance file is read-only."));
            }
            staged.commit(path)?;
        } else {
            staged.commit_new(path)?;
        }
        Ok(())
    };
    let decisions = &mut guidance.decisions;
    let find = |id: &str| {
        decisions.iter().position(|d| d.id == id).ok_or_else(|| ApiError::not_found("This decision no longer exists."))
    };
    match change {
        Change::Brief(text) => {
            if text.len() > 64 * 1024 {
                return Err(ApiError::bad_request("Keep the brief within 64 KiB."));
            }
            save(&dir.join(BRIEF), text.as_bytes())?;
            guidance.brief = text;
            return Ok(Json(guidance.versioned()));
        }
        Change::Add(Remember { content, supersedes }) => {
            let previous = supersedes.as_deref().map(find).transpose()?;
            let content = content.validate(previous.map(|i| &decisions[i].content))?;
            // Navigation or a disconnected tab can lose the HTTP response
            // after the write. An exact retry must keep the original identity.
            if decisions.iter().any(|d| !d.retired && d.content == content && d.supersedes == supersedes) {
                return Ok(Json(guidance));
            }
            if let Some(i) = previous {
                if decisions[i].retired {
                    return Err(ApiError::bad_request("This decision has already been superseded."));
                }
                decisions[i].retired = true;
            }
            decisions.push(Decision { id: new_id(), created_at: now(), content, supersedes, retired: false });
        }
        Change::Edit(id, mut content) => {
            let i = find(&id)?;
            // Preserve citations on a wording edit. A superseding answer
            // has its own evidence and does not inherit these fields.
            let previous = &decisions[i].content;
            content.source = content.source.or_else(|| previous.source.clone()).filter(|s| !s.trim().is_empty());
            content.reason = content.reason.or_else(|| previous.reason.clone()).filter(|s| !s.trim().is_empty());
            decisions[i].content = content.validate(Some(previous))?;
        }
        Change::Forget(id) => {
            let i = find(&id)?;
            decisions.remove(i);
            for d in decisions.iter_mut().filter(|d| d.supersedes.as_deref() == Some(id.as_str())) {
                d.supersedes = None;
            }
        }
    }
    if !dir.join("memory").try_exists()? {
        fs::create_dir(dir.join("memory"))?;
    }
    save(&dir.join(MEMORY), &serde_json::to_vec_pretty(decisions).expect("decisions serialize"))?;
    Ok(Json(guidance.versioned()))
}

pub async fn brief(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Query(expected): Query<Expected>,
    Json(body): Json<Brief>,
) -> ApiResult<Json<Guidance>> {
    change(app, id, expected, Change::Brief(body.brief)).await
}

pub async fn remember(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Query(expected): Query<Expected>,
    Json(body): Json<Remember>,
) -> ApiResult<Json<Guidance>> {
    change(app, id, expected, Change::Add(body)).await
}

pub async fn edit(
    State(app): State<AppState>,
    Path((id, decision)): Path<(String, String)>,
    Query(expected): Query<Expected>,
    Json(body): Json<Content>,
) -> ApiResult<Json<Guidance>> {
    change(app, id, expected, Change::Edit(decision, body)).await
}

pub async fn forget(
    State(app): State<AppState>,
    Path((id, decision)): Path<(String, String)>,
    Query(expected): Query<Expected>,
) -> ApiResult<Json<Guidance>> {
    change(app, id, expected, Change::Forget(decision)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_context_preserves_complete_wording_and_excludes_unrelated_targets() {
        let temp = tempfile::tempdir().unwrap();
        let meta = temp.path().join(".vangogh");
        fs::create_dir_all(meta.join("memory")).unwrap();
        let (file, other, thread) = (new_id(), new_id(), new_id());
        let decision = |text: &str, scope: String| serde_json::json!({"id":new_id(),"createdAt":now(),"text":text,"scope":scope,"retired":false});
        let mut records = vec![
            decision(&format!("{} except on payment", "x".repeat(650)), format!("File {file} · Layers 1:1, 1:2")),
            decision("other design", format!("File {other}")),
            decision("other layer", format!("File {file} · Layers 1:3")),
            decision("own thread", format!("Thread {thread}")),
            decision("private thread", format!("Thread {other}")),
        ];
        records.extend((0..20).map(|_| decision("general", String::new())));
        fs::write(meta.join(MEMORY), serde_json::to_vec(&records).unwrap()).unwrap();
        let active =
            context(&meta, &file, Some(&thread), &["1:2".parse().unwrap()], None, None, "").unwrap().excerpt.unwrap();
        assert!(active.contains("except on payment") && active.contains("own thread") && active.contains("general"));
        assert!(
            !active.contains("other design") && !active.contains("other layer") && !active.contains("private thread")
        );
        let fresh = context(&meta, &file, None, &[], None, None, "").unwrap().excerpt.unwrap();
        assert!(fresh.contains("other layer") && !fresh.contains("own thread"));
    }

    #[test]
    fn a_screen_inherits_component_rules_only_through_its_visible_instances() {
        use serde_json::json;
        use vangogh_doc::{Actor, Doc, IdGen};
        let mut doc = Doc::new_with_page("Page");
        let mut ids = IdGen::for_session(1, &doc);
        let commands = vangogh_commands::Registry::standard();
        let mut add =
            |name: &str, args| commands.exec(&mut doc, &mut ids, Actor::System, name, args).unwrap().1.unwrap()[0];
        let main = add("frame.create", json!({"w":90,"h":20,"name":"Button"}));
        let label = add("text.create", json!({"parent":main,"characters":"Buy"}));
        let component = add("component.create", json!({"ids":[main]}));
        let screen = add("frame.create", json!({"device":"phone","name":"Checkout"}));
        let instance = add("instance.create", json!({"component":component,"parent":screen}));
        let other = add("frame.create", json!({"device":"phone","name":"Unrelated"}));
        let temp = tempfile::tempdir().unwrap();
        let meta = temp.path();
        fs::create_dir(meta.join("memory")).unwrap();
        let file = new_id();
        let records=[("local exception",instance),("brand face",component),("short label",label)]
            .map(|(text,id)|json!({"id":new_id(),"createdAt":now(),"text":text,"scope":format!("File {file} · Layers {id}"),"retired":false}));
        fs::write(meta.join(MEMORY), serde_json::to_vec(&records).unwrap()).unwrap();
        let read = |root, restricted: bool| {
            context(meta, &file, None, &[root], Some(&doc), restricted.then_some(&[root][..]), "")
                .unwrap()
                .excerpt
                .unwrap_or_default()
        };
        for root in [screen, instance] {
            let full = read(root, false);
            assert!(full.contains("brand face") && full.contains("short label"), "{full}");
            assert!(full.find("local exception").unwrap() < full.find("brand face").unwrap());
            let scoped = read(root, true);
            assert!(
                scoped.contains("local exception") && !scoped.contains("brand face") && !scoped.contains("short label")
            );
        }
        assert!(read(other, false).is_empty());
    }

    #[test]
    fn layer_decisions_preserve_local_exceptions_and_respect_read_scope() {
        use vangogh_doc::{Actor, Doc, IdGen};
        let mut doc = Doc::new_with_page("Page");
        let mut ids = IdGen::for_session(1, &doc);
        vangogh_commands::Registry::standard()
            .exec(
                &mut doc,
                &mut ids,
                Actor::System,
                "markup.apply",
                serde_json::json!({"markup":r#"<Frame name="Row"><Text>A</Text><Text>B</Text></Frame>"#}),
            )
            .unwrap();
        let parent = doc.children(doc.pages()[0])[0];
        let target = doc.children(parent)[0];
        let other = doc.children(parent)[1];
        let temp = tempfile::tempdir().unwrap();
        let meta = temp.path();
        fs::create_dir(meta.join("memory")).unwrap();
        let file = new_id();
        let mut records = [("local exception",target,false),("row preference",parent,false),("page preference",doc.pages()[0],false),("sibling",other,false),("old rule",target,true)]
            .map(|(text,id,retired)|serde_json::json!({"id":new_id(),"createdAt":now(),"text":text,"scope":format!("File {file} · Layers {id}"),"retired":retired})).to_vec();
        records.push(serde_json::json!({"id":new_id(),"createdAt":now(),"text":"shared rule","scope":format!("File {file} · Layers {target}, {other} · Dense only"),"retired":false}));
        fs::write(meta.join(MEMORY), serde_json::to_vec(&records).unwrap()).unwrap();
        let scoped = |readable: Option<&[NodeId]>| {
            context(meta, &file, None, &[target], Some(&doc), readable, "").unwrap().excerpt.unwrap()
        };
        let broad = scoped(None);
        assert!(broad.find("local exception").unwrap() < broad.find("row preference").unwrap());
        assert!(!broad.contains("sibling") && !broad.contains("old rule"));
        assert!(broad.find("row preference").unwrap() < broad.find("page preference").unwrap());
        let restricted = scoped(Some(&[target]));
        assert!(!restricted.contains("row preference") && !restricted.contains("page preference"));
        assert!(restricted.contains("shared rule") && restricted.contains("Dense only"));
        assert!(!restricted.contains(&other.to_string()), "{restricted}");
    }

    #[test]
    fn guidance_keeps_unicode_and_the_last_selected_layer_without_expanding_every_id() {
        let temp = tempfile::tempdir().unwrap();
        let meta = temp.path();
        fs::create_dir(meta.join("memory")).unwrap();
        let file = new_id();
        let ids: Vec<_> = (1..=1200).map(|i| format!("1:{i}")).collect();
        let scope = format!("File {file} · Layers {} and 1190 more", ids[..10].join(", "));
        let text = format!("{}🛒", "中".repeat(1999));
        let general = serde_json::json!({"id":new_id(),"createdAt":now(),"text":"general","retired":false});
        let selected =
            serde_json::json!({"id":new_id(),"createdAt":now(),"text":text,"scope":scope,"layers":ids,"retired":false});
        fs::write(meta.join(MEMORY), serde_json::to_vec(&[general, selected]).unwrap()).unwrap();
        let last = context(meta, &file, None, &[NodeId::new(1, 1200)], None, None, "").unwrap().excerpt.unwrap();
        assert!(last.contains(&text) && last.contains(&scope) && last.contains("1:1200"));
        assert!(!last.contains("1:1199") && !last.contains("general") && last.contains("omitted"));
        assert!(last.len() < 7000);
        let other = context(meta, &file, None, &[NodeId::new(1, 1201)], None, None, "").unwrap().excerpt.unwrap();
        assert!(other.contains("general") && !other.contains(&text));
    }

    #[test]
    fn guidance_charges_escapes_before_admitting_an_entry() {
        let temp = tempfile::tempdir().unwrap();
        let meta = temp.path();
        fs::create_dir(meta.join("memory")).unwrap();
        let record = |text: &str| serde_json::json!({"id":new_id(),"createdAt":now(),"text":text,"retired":false});
        let oversized = ["<".repeat(2000), "\0".repeat(2000), "x".repeat(6000)];
        for text in oversized {
            fs::write(meta.join(MEMORY), serde_json::to_vec(&[record("still available"), record(&text)]).unwrap())
                .unwrap();
            let message = context(meta, &new_id(), None, &[], None, None, "").unwrap().excerpt.unwrap();
            assert!(message.len() < 500 && message.contains("omitted") && message.contains("still available"));
        }
    }
}
