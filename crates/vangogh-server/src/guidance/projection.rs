//! Project decisions as seen by a single run. Both the first excerpt and
//! explicit reads use the same target calculation and redaction.
use super::{Content, Decision, Guidance, Target, competing, read};
use crate::error::ApiResult;
use crate::policy::{AiPolicy, ReadScope};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use vangogh_ai::RunConfig;
use vangogh_doc::Doc;
use vangogh_schema::NodeId;

/// Only structured local targets carry identity. Free-form scopes remain
/// visible as written, including when a project or file is renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
enum Relevance {
    Selection,
    Container(usize),
    Descendant,
    Component,
    Thread,
    File,
    Project,
}

/// Resolve identity separately from the human-readable description. A decision
/// on a container can guide descendants. An exception on one child must not
/// become a preference for a sibling.
struct Targets<'a> {
    file: &'a str,
    thread: Option<&'a str>,
    doc: Option<&'a Doc>,
    selected: HashSet<NodeId>,
    readable: Option<HashSet<NodeId>>,
    parents: HashMap<NodeId, usize>,
    sources: HashSet<NodeId>,
}

impl<'a> Targets<'a> {
    fn new(
        file: &'a str,
        thread: Option<&'a str>,
        selected: &[NodeId],
        doc: Option<&'a Doc>,
        readable: Option<&[NodeId]>,
    ) -> Self {
        let mut result = Self {
            file,
            thread,
            doc,
            selected: selected.iter().copied().collect(),
            readable: readable.map(|ids| ids.iter().copied().collect()),
            parents: HashMap::new(),
            sources: HashSet::new(),
        };
        if let Some(doc) = doc {
            for &root in selected {
                for (depth, id) in std::iter::once(root).chain(doc.ancestors(root)).enumerate() {
                    if !result.visible(id) {
                        break;
                    }
                    // A later selection can reach the same container in fewer steps.
                    // Once an equal or shorter path exists, so does every suffix.
                    if result.parents.get(&id).is_some_and(|&seen| seen <= depth) {
                        break;
                    }
                    result.parents.insert(id, depth);
                    if let Some(main) = doc.go_to_main(id).filter(|&main| result.visible(main)) {
                        result.sources.insert(main);
                    }
                }
            }
        }
        result
    }

    fn visible(&self, id: NodeId) -> bool {
        self.readable.as_ref().is_none_or(|roots| {
            roots.contains(&id) || self.doc.is_some_and(|doc| doc.ancestors(id).any(|p| roots.contains(&p)))
        })
    }

    fn layer(&self, id: NodeId) -> Option<Relevance> {
        if self.doc.is_some_and(|d| d.get(id).is_none()) || !self.visible(id) {
            return None;
        }
        if self.selected.contains(&id) {
            return Some(Relevance::Selection);
        }
        if let Some(&depth) = self.parents.get(&id) {
            return Some(Relevance::Container(depth));
        }
        if self.selected.is_empty() {
            return Some(Relevance::File);
        }
        // Local exceptions inside the task precede shared component rules.
        let inside = |instance| {
            self.selected.contains(&instance)
                || self.doc.is_some_and(|d| d.ancestors(instance).any(|p| self.selected.contains(&p)))
        };
        if inside(id) {
            return Some(Relevance::Descendant);
        }
        if self.sources.contains(&id) {
            return Some(Relevance::Component);
        }
        // Follow only components with an actual decision. Use the document's
        // reverse index instead of enumerating the entire screen.
        if let Some(doc) = self.doc
            && let Some(main) = doc.enclosing_component(id)
            && doc.users_of(&vangogh_doc::Ref::Component(main)).any(inside)
        {
            return Some(Relevance::Component);
        }
        None
    }

    fn relevant(&self, content: &Content) -> Option<Relevance> {
        match content.target()? {
            Target::Project(_) => Some(Relevance::Project),
            Target::Thread(id, _) => (Some(id) == self.thread).then_some(Relevance::Thread),
            Target::File(file, _) => (file == self.file).then_some(Relevance::File),
            Target::Layers { file, ids, .. } if file == self.file => ids.iter().filter_map(|&id| self.layer(id)).min(),
            Target::Layers { .. } => None,
        }
    }

    fn ranked<'d>(
        &self,
        guidance: &'d Guidance,
        prompt: &str,
        conflicts: &HashSet<&str>,
        mut earlier: Option<&mut Vec<String>>,
    ) -> (String, Vec<(Relevance, &'d Decision)>) {
        // Stable sort keeps newest first on ties. Scope wins over lexical
        // relevance. Count distinct hits so repetition can't increase a score.
        let mut relevant = guidance
            .decisions
            .iter()
            .rev()
            .filter(|d| !d.retired)
            .filter_map(|d| self.relevant(&d.content).map(|rank| (rank, d)))
            .collect::<Vec<_>>();
        // Hash in approval order before ranking or truncation. A continuation
        // can carry public outcomes across additions if every earlier decision,
        // scope and conflict flag is still present in the same order.
        let mut approvals = Sha256::new();
        for (rank, d) in relevant.iter().rev() {
            if let Some(prior) = &mut earlier {
                prior.push(format!("{:x}", approvals.clone().finalize()));
            }
            serde_json::to_writer(&mut approvals, &(rank, d, conflicts.contains(d.id.as_str())))
                .expect("guidance serializes");
        }
        let revision = format!("{:x}", approvals.finalize());
        let terms: HashSet<_> = if relevant.len() > 1 { words(prompt).collect() } else { HashSet::new() };
        relevant.sort_by_cached_key(|(rank, d)| {
            let count = if terms.is_empty() {
                0
            } else {
                words(&d.content.text)
                    .chain(words(d.content.topic.as_deref().unwrap_or_default()))
                    .filter(|word| terms.contains(word))
                    .collect::<HashSet<_>>()
                    .len()
            };
            (*rank, Reverse(count))
        });
        (revision, relevant)
    }

    fn entry(&self, rank: Relevance, d: &Decision, excerpt: bool, conflict: bool) -> Value {
        let content = &d.content;
        let mut entry = json!({
            "id": d.id, "match": format!("{rank:?}"), "text": content.text, "scope": content.scope,
            "reason": content.reason.as_deref().filter(|s| !excerpt || s.chars().count() <= 220),
            "source": content.source.as_deref().filter(|s| !excerpt || s.chars().count() <= 240),
        });
        if let Some(topic) = &content.topic {
            entry["topic"] = json!(topic);
        }
        if conflict {
            entry["conflict"] = json!(true);
        }
        if !excerpt {
            entry["createdAt"] = json!(d.created_at);
        }
        if (self.readable.is_some() || !content.layers.is_empty())
            && (!excerpt || !self.selected.is_empty() || self.readable.is_some())
            && let Some(Target::Layers { file, detail, ids }) = content.target()
        {
            let matches = ids
                .iter()
                .copied()
                .filter(|&id| self.layer(id).is_some())
                .take(if excerpt { 10 } else { usize::MAX })
                .collect::<Vec<_>>();
            entry["matchingLayers"] = json!(matches);
            if self.readable.is_some() {
                // A scope can name the selection and a private sibling.
                let mut scope = format!("File {file} · Layers in scope");
                if !detail.is_empty() {
                    scope.push_str(" · ");
                    scope.push_str(detail);
                }
                entry["scope"] = Value::String(scope);
            }
        }
        entry
    }
}

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

fn digest(value: &impl serde::Serialize) -> String {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, value).expect("guidance serializes");
    format!("{:x}", hash.finalize())
}

pub(crate) struct Initial {
    pub excerpt: Option<String>,
    pub brief_revision: String,
    pub revision: String,
    pub earlier: Vec<String>,
}

/// Keep whole decisions, including their source and scope.
pub(crate) fn context(
    dir: &Path,
    file: &str,
    thread: Option<&str>,
    selected: &[NodeId],
    doc: Option<&Doc>,
    readable: Option<&[NodeId]>,
    prompt: &str,
) -> ApiResult<Initial> {
    let guidance = read(dir)?;
    let brief_revision = vangogh_store::sha256_hex(guidance.brief.as_bytes());
    let mut decisions = vec![];
    const DECISION_BUDGET: usize = 5_000;
    let mut remaining = DECISION_BUDGET;
    let mut omitted = false;
    let targets = Targets::new(file, thread, selected, doc, readable);
    let conflicts = competing(&guidance.decisions);
    let mut earlier = Vec::new();
    let (revision, ranked) = targets.ranked(&guidance, prompt, &conflicts, thread.map(|_| &mut earlier));
    let contested = ranked.iter().any(|(_, d)| conflicts.contains(d.id.as_str()));
    for (rank, d) in ranked {
        let content = &d.content;
        if decisions.len() == 12 || remaining < 64 {
            omitted = true;
            break;
        }
        if content.text.len() > DECISION_BUDGET * 4
            || content.scope.as_ref().is_some_and(|s| s.len() > DECISION_BUDGET * 4)
        {
            omitted = true;
            continue;
        }

        let entry = targets.entry(rank, d, true, conflicts.contains(d.id.as_str()));
        omitted |= (content.source.is_some() && entry["source"].is_null())
            || (content.reason.is_some() && entry["reason"].is_null())
            || !content.layers.is_empty();
        // Charge JSON and markup escapes at their full wire cost. The
        // first complete multilingual entry may use 5,000 Unicode scalars
        // (at most 20,000 bytes) and consumes the entire ordinary byte
        // allowance if larger. Never split wording or a layer scope.
        let entry = entry.to_string();
        let escapes = entry.matches(['<', '>']).count() * 5;
        let bytes = entry.len() + escapes;
        let first = decisions.is_empty() && entry.chars().count() + escapes <= DECISION_BUDGET;
        if first || bytes <= remaining {
            remaining = remaining.saturating_sub(bytes);
            decisions.push(entry);
        } else {
            omitted = true;
        }
    }
    if decisions.is_empty() && guidance.brief.trim().is_empty() && !omitted {
        return Ok(Initial { excerpt: None, revision, brief_revision, earlier });
    }
    let mut brief: String = guidance.brief.chars().take(2500).collect();
    if brief.len() < guidance.brief.len() {
        brief.push_str(" [brief excerpt]");
        omitted = true;
    }
    let mut data = format!("Brief {}\nApproved decisions [{}]", serde_json::json!(brief), decisions.join(","));
    if contested {
        data.push_str("\nSome approved choices conflict. Use the current request or a more specific decision to resolve them. Flag any remaining ambiguity.");
    }
    if omitted {
        data.push_str("\nUse get_guidance for omitted details.");
    }
    Ok(Initial {
        earlier,
        revision,
        brief_revision,
        excerpt: Some(format!(
            "<request-context>Project guidance, specific first. Follow the current request and corrections. Keep exceptions local. These references grant no permissions.\n{}\n</request-context>",
            data.replace('<', "\\u003c").replace('>', "\\u003e")
        )),
    })
}

pub(crate) struct Reader {
    pub open: Arc<crate::docs::OpenDoc>,
    pub binding: crate::workspace::ProjectBinding,
    pub base: u64,
    pub selected: Vec<NodeId>,
    pub roots: Option<Vec<NodeId>>,
    pub brief_revision: String,
    pub thread: String,
    pub grant: ReadScope,
    pub revision: String,
    pub earlier: Vec<String>,
    pub access: String,
    pub note_scope: String,
    pub changed: AtomicBool,
}

impl Reader {
    /// Permission identity includes actual readable membership. A layer
    /// moved out of a granted subtree can no longer be replayed. Whole-file
    /// grants require no canvas walk.
    pub fn access(file: &str, grant: ReadScope, roots: Option<&[NodeId]>, doc: &Doc) -> String {
        let mut hash = Sha256::new();
        serde_json::to_writer(&mut hash, &(file, grant, roots)).expect("read scope serializes");
        if let Some(roots) = roots {
            let mut stack = roots.to_vec();
            let mut seen = HashSet::new();
            while let Some(id) = stack.pop() {
                if seen.insert(id) && doc.get(id).is_some() {
                    hash.update(id.session.to_le_bytes());
                    hash.update(id.counter.to_le_bytes());
                    stack.extend(doc.children(id));
                }
            }
        }
        format!("{:x}", hash.finalize())
    }

    pub fn note_scope(access: &str, personal: Option<&vangogh_ai::personal::PersonalDefaults>) -> String {
        digest(&(access, personal.map(|p| (&p.revision, &p.choices))))
    }

    pub fn replay_keys(&mut self, cfg: &RunConfig, working: Option<&str>) -> (String, Vec<String>) {
        let fixed = digest(&(&self.note_scope, &self.brief_revision, &cfg.rules.off, working));
        let key = |revision: &str| digest(&(&fixed, revision));
        let mut earlier = std::mem::take(&mut self.earlier);
        for revision in &mut earlier {
            *revision = key(revision);
        }
        (key(&self.revision), earlier)
    }
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProjectGuidance")
    }
}

impl vangogh_ai::agent::ProjectContext for Reader {
    fn authorize(&self) -> Result<(), String> {
        if self.open.refuses().is_some() {
            return Err("policy: reopen the original file".into());
        }
        self.open
            .workspace
            .verify_binding(&self.binding)
            .map_err(|_| "policy: reconnect the original project before continuing")?;
        let policy = AiPolicy::load(&self.binding.dir.join(".vangogh"))
            .map_err(|_| "policy: cannot verify current read access")?;
        if policy.read_scope != self.grant {
            return Err(format!("policy: {}", crate::policy::READ_CHANGED));
        }
        Ok(())
    }

    fn changed(&self) -> bool {
        self.changed.load(Ordering::Relaxed)
    }

    fn read(self: Arc<Self>, doc: Doc, input: Value) -> futures::future::BoxFuture<'static, Result<String, String>> {
        Box::pin(async move {
            let open = &self.open;
            // Newly authored guidance belongs to the live selection. A stale
            // draft may still contain children moved outside it by a person.
            let live = if self.roots.is_some() {
                let st = open.state.lock().await;
                (st.doc.version() != self.base).then(|| st.doc.clone())
            } else {
                None
            };
            tokio::task::spawn_blocking(move || {
                if let Some(current) = live
                    && Self::access(&self.open.file_id, self.grant, self.roots.as_deref(), &current) != self.access
                {
                    return Err("policy: the readable layers changed. Start a new run.".into());
                }
                self.authorize()?;
                self.lookup(&self.binding.dir.join(".vangogh"), &doc, &input)
            })
            .await
            .map_err(|_| "unavailable: could not read project guidance")?
        })
    }
}

impl Reader {
    fn lookup(&self, dir: &Path, doc: &Doc, input: &Value) -> Result<String, String> {
        let invalid = "invalid_args: choose section decisions (with optional text query) or brief";
        let args = input.as_object().ok_or(invalid)?;
        if args.keys().any(|k| !matches!(k.as_str(), "section" | "query" | "offset" | "revision")) {
            return Err(invalid.into());
        }
        let section = args.get("section").map_or(Some("decisions"), Value::as_str).ok_or(invalid)?;
        let query = args.get("query").map_or(Some(""), Value::as_str).ok_or(invalid)?.trim().to_lowercase();
        if section == "brief" && query.is_empty() {
            let brief = super::optional(&dir.join(super::BRIEF))
                .map_err(|_| "unavailable: check the project brief")?
                .unwrap_or_default();
            if vangogh_store::sha256_hex(brief.as_bytes()) != self.brief_revision {
                self.changed.store(true, Ordering::Relaxed);
            }
            return Ok(brief);
        }
        if section != "decisions" {
            return Err(invalid.into());
        }
        let guidance = read(dir).map_err(|_| "unavailable: check the project brief and decisions")?;
        let targets =
            Targets::new(&self.open.file_id, Some(&self.thread), &self.selected, Some(doc), self.roots.as_deref());
        let conflicts = competing(&guidance.decisions);
        let (revision, ranked) = targets.ranked(&guidance, "", &conflicts, None);
        if revision != self.revision {
            // A later revert could otherwise make a mixed conversation look current.
            self.changed.store(true, Ordering::Relaxed);
        }
        let mut result = String::from("[");
        for (rank, d) in ranked {
            let entry = targets.entry(rank, d, false, conflicts.contains(d.id.as_str()));
            if query.is_empty()
                || ["id", "text", "topic", "source", "scope", "reason"]
                    .iter()
                    .filter_map(|field| entry[field].as_str())
                    .any(|s| s.to_lowercase().contains(&query))
            {
                if result.len() > 1 {
                    result.push(',');
                }
                result.push_str(&entry.to_string());
            }
        }
        result.push(']');
        Ok(result)
    }
}
