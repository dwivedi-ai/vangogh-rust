//! Changes vanGogh refused and no later step made.
//!
//! A refused change leaves no trace in the design, so checking the design can't show that it is
//! missing. It counts as made when later changes by the same tool set the same fields on the same
//! layers, whatever the route. What is left is asked about once, at `finish`, and stays in the receipt.
use crate::{Step, completion::Effect, verify::Verification};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;
use vangogh_doc::Doc;
use vangogh_schema::NodeId;

/// A field of a layer, and which part of it the call was about, such as the colour it replaces.
type Field = (Option<NodeId>, String, String);

/// Input whose value says what a call is about. In any other field, a new value corrects the old one.
const ABOUT: &[&str] = &["path", "paths", "from", "find", "match", "start", "slot", "slots", "key", "field"];
/// Text a person reads, which may look like a layer id ("9:41").
const PROSE: &[&str] = &["name", "characters", "text", "find", "replace"];

/// What a refused change was for, read when it was refused.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refusal {
    tool: String,
    fields: BTreeSet<Field>,
    /// Fields the tool doesn't have, with their values: a retry gives the value to another one.
    misspelt: BTreeSet<(Field, String)>,
    /// New layers, and how many of each.
    new: Vec<(New, usize)>,
    /// What a call that couldn't be read said: a retry says it all again, in one call.
    words: BTreeMap<String, usize>,
    /// Layers it names that weren't there: they can't have been deleted since.
    missing: BTreeSet<NodeId>,
}

/// A new layer, by its name or text, else by its kind. The parent is left out where the call doesn't say it.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct New {
    said: String,
    parent: Option<NodeId>,
    place: String,
}

impl Refusal {
    pub fn new(tool: &str, input: &Value, schema: &Value, doc: &Doc) -> Self {
        if let Some(unread) = Self::unread(input) {
            return unread;
        }
        let mut call = Call::read(tool, input);
        if input["markup"].is_null() {
            let mut takes = Parts::default();
            takes.collect("", schema, &[]);
            let mut takes: BTreeSet<_> = takes.fields.into_iter().map(|(field, _)| field).collect();
            // Some fields hold names of the design's own, such as an instance's properties.
            for (field, of) in schema["properties"].as_object().into_iter().flatten() {
                let open = !of["additionalProperties"].is_null() && of["additionalProperties"] != false;
                takes.extend(input[field].as_object().filter(|_| open).into_iter().flat_map(|all| all.keys().cloned()));
            }
            (call.fields, call.misspelt) = call.fields.into_iter().partition(|(f, _)| takes.contains(&f.1));
        }
        // A layer named under a field the tool doesn't have, such as `id` for `ids`, is among its layers already.
        call.misspelt.retain(|(_, value)| words(value).any(|w| w.parse::<NodeId>().is_err()));
        let there = |parent: Option<NodeId>| parent.filter(|id| doc.get(*id).is_some());
        let new = call.new.into_iter().map(|(new, n)| (New { parent: there(new.parent), ..new }, n)).collect();
        let fields = call.fields.into_iter().map(|(f, _)| f).collect();
        Self { tool: tool.into(), fields, misspelt: call.misspelt, new, ..Self::default() }.missing(doc)
    }

    /// A call of a command that doesn't exist: the right one gets the same layers and values (`args`).
    pub fn unknown(input: &Value, args: &Value, doc: &Doc) -> Self {
        fn values(value: &Value, said: &mut Vec<String>) {
            match value {
                Value::Array(all) => all.iter().for_each(|v| values(v, said)),
                Value::Object(all) => all.values().for_each(|v| values(v, said)),
                _ => said.extend(words(&value.to_string())),
            }
        }
        if let Some(unread) = Self::unread(input) {
            return unread;
        }
        let mut said = vec![];
        values(args, &mut said);
        let ids: BTreeSet<NodeId> = said.iter().filter_map(|w| w.parse().ok()).collect();
        let fields = ids.into_iter().map(|id| (Some(id), String::new(), String::new())).collect();
        Self { fields, words: counted(said), ..Self::default() }.missing(doc)
    }

    /// A call whose JSON is broken, or cut off in its last word.
    fn unread(input: &Value) -> Option<Self> {
        let raw = input[crate::messages::INVALID_JSON].as_str()?;
        let mut said: Vec<_> = words(raw.split_once("\"args\"").map_or(raw, |(_, args)| args)).collect();
        said.pop();
        Some(Self { words: counted(said), ..Self::default() })
    }

    fn missing(mut self, doc: &Doc) -> Self {
        let layers = self.fields.iter().chain(self.misspelt.iter().map(|(f, _)| f)).filter_map(|f| f.0);
        self.missing = layers.filter(|id| doc.get(*id).is_none()).collect();
        self
    }

    fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.misspelt.is_empty() && self.new.is_empty()
    }

    /// What of it `later` steps did not make in `doc`, the final design. None: it was all made.
    pub fn left(&self, later: &[Step], doc: &Doc) -> Option<Self> {
        // Only what changed the design counts, or found it so already: not a read, nor what `finish` says.
        let changes = || later.iter().filter(|s| matches!(s.effect, Effect::Changed(_) | Effect::Unchanged));
        // A layer made and then deleted is not in the design.
        let lasts =
            |s: &&Step| !matches!(&s.effect, Effect::Changed(made) if made.iter().any(|&id| doc.get(id).is_none()));
        let repeats = |s: &Step| {
            let said = counted(words(&s.input.to_string()));
            self.words.iter().all(|(word, n)| said.get(word).is_some_and(|m| m >= n))
        };
        // Every change of these layers names them. If it said nothing else, only the next one can be the retry.
        let named = self.words.keys().all(|word| word.parse::<NodeId>().is_ok());
        let next = if named { 1 } else { usize::MAX };
        if !self.words.is_empty() && changes().take(next).filter(lasts).any(repeats) {
            return None;
        }
        let (mut made, mut fields, mut values) = (BTreeMap::new(), BTreeSet::new(), BTreeSet::new());
        for step in changes().filter(|s| s.tool == self.tool) {
            let call = Call::read(&step.tool, &step.input);
            for (field, value) in call.fields.into_iter().chain(call.misspelt) {
                if !self.fields.contains(&field) {
                    values.insert((field.0, value));
                }
                fields.insert(field);
            }
            for (new, n) in call.new.into_iter().filter(|_| lasts(&step)) {
                let anywhere = new.parent.map(|_| New { parent: None, ..new.clone() });
                anywhere.into_iter().chain([new]).for_each(|new| *made.entry(new).or_insert(0) += n);
            }
        }
        let settled = |f: &Field| {
            let deleted = |id: NodeId| doc.get(id).is_none() && !self.missing.contains(&id);
            f.0.is_some_and(deleted) || fields.contains(f)
        };
        let mut left = self.clone();
        left.fields.retain(|f| !settled(f));
        left.misspelt.retain(|(f, value)| !settled(f) && !values.contains(&(f.0, value.clone())));
        left.new.retain(|(new, n)| made.get(new).is_none_or(|m| m < n));
        // One that says nothing to look for can only be repeated: its author knows if it was made.
        (self.is_empty() || !left.is_empty()).then_some(left)
    }
}

/// What a call sets, with the values, and what it makes.
#[derive(Default)]
struct Call {
    fields: BTreeSet<(Field, String)>,
    /// Attributes its tags don't take.
    misspelt: BTreeSet<(Field, String)>,
    new: BTreeMap<New, usize>,
}

impl Call {
    fn read(tool: &str, input: &Value) -> Self {
        let mut call = Self::default();
        if let Some(markup) = input["markup"].as_str() {
            call.markup(markup, input["parent"].as_str().and_then(|id| id.parse().ok()));
            return call;
        }
        let verb = tool.rsplit('_').next().unwrap_or_default();
        let said: Vec<_> = ["name", "characters"].iter().filter_map(|k| input[k].as_str()).collect();
        if ["create", "add", "place"].iter().any(|v| verb.starts_with(v))
            && (!said.is_empty() || !input["parent"].is_null())
        {
            // What it shows, such as a picture's hash, can be the very thing the refused call got wrong.
            let place: &[&str] = if said.is_empty() { &["x", "y", "hash", "component"] } else { &["x", "y"] };
            let place = place.iter().map(|k| input[k].to_string()).collect::<Vec<_>>().join(" ");
            call.makes(&said, verb, input["parent"].as_str().and_then(|id| id.parse().ok()), place);
            return call;
        }
        // Here `list` picks fills or strokes. Elsewhere it is a kind of list.
        let list: &[&str] = if input["paints"].is_null() { &[] } else { &["list"] };
        let mut parts = Parts::default();
        parts.collect("", input, &[ABOUT, list].concat());
        let layers = if parts.layers.is_empty() { vec![None] } else { parts.layers.into_iter().map(Some).collect() };
        parts.about.extend(parts.about.is_empty().then(String::new));
        call.fields.extend(layers.iter().map(|id| ((*id, String::new(), String::new()), String::new())));
        for (id, about) in layers.iter().flat_map(|id| parts.about.iter().map(move |a| (id, a))) {
            call.fields.extend(parts.fields.iter().map(|(f, v)| ((*id, f.clone(), about.clone()), v.clone())));
        }
        call
    }

    fn makes(&mut self, said: &[&str], kind: &str, parent: Option<NodeId>, place: String) {
        let unnamed = [kind];
        for said in if said.is_empty() { &unnamed } else { said } {
            let new = New { said: (*said).to_owned(), parent, place: place.clone() };
            *self.new.entry(new).or_default() += 1;
        }
    }

    /// Reads tags, not a tree: refused markup may not parse.
    fn markup(&mut self, markup: &str, parent: Option<NodeId>) {
        for (i, tag) in markup.split('<').skip(1).filter(|t| !t.starts_with('/')).enumerate() {
            let mut fields: Vec<(String, String)> = vec![];
            let mut rest = tag.trim_start_matches(|c: char| c.is_alphanumeric());
            let kind = &tag[..tag.len() - rest.len()];
            while let Some(at) = rest.find(['=', '>']) {
                // Attributes without a value, then the one this value is for.
                let names = rest[..at].trim_end_matches('/').split_whitespace();
                fields.extend(names.map(|name| (name.to_owned(), String::new())));
                let closes = rest.as_bytes()[at] == b'>';
                rest = &rest[at + 1..];
                if closes {
                    break;
                }
                let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '{'));
                let end = match quote {
                    Some('{') => rest.find('}').map(|i| i + 1),
                    Some(q) => rest[1..].find(q).map(|i| i + 2),
                    None => rest.find([' ', '\n', '/', '>']),
                }
                .unwrap_or(rest.len());
                if let Some(last) = fields.last_mut() {
                    last.1 = rest[..end].trim_matches(['"', '\'']).to_owned();
                }
                rest = &rest[end..];
            }
            let text = vangogh_commands::text_markup::parse(rest).map_or_else(|_| rest.to_owned(), |t| t.characters);
            let text = text.trim();
            let value = |name: &str| fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
            if let Some(id) = value("id").and_then(|id| id.parse::<NodeId>().ok()) {
                fields.extend((!text.is_empty()).then(|| ("text".to_owned(), text.to_owned())));
                for (name, value) in fields {
                    let takes = matches!(&*name, "id" | "text") || vangogh_commands::markup::takes(kind, &name);
                    let to = if takes { &mut self.fields } else { &mut self.misspelt };
                    to.insert(((Some(id), name, String::new()), value));
                }
            } else {
                let said: Vec<_> = value("name").into_iter().chain((!text.is_empty()).then_some(text)).collect();
                // Agents move a named layer when they try again. One without a name has only its place.
                let place = if said.is_empty() { format!("{:?} {:?}", value("x"), value("y")) } else { String::new() };
                // Only the first tag is surely at the top, in the parent the call names.
                self.makes(&said, kind, parent.filter(|_| i == 0), place);
            }
        }
    }
}

fn words(text: &str) -> impl Iterator<Item = String> {
    let text = text.replace("\\n", " ").to_lowercase();
    let split: Vec<_> = text.split(|c: char| !c.is_alphanumeric() && !"#:.-".contains(c)).map(str::to_owned).collect();
    split.into_iter().map(|w| w.trim_matches([':', '.', '-']).to_owned()).filter(|w| !w.is_empty())
}

fn counted(words: impl IntoIterator<Item = String>) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    words.into_iter().for_each(|word| *counts.entry(word).or_default() += 1);
    counts
}

/// The layers a call names, its fields with their values, and the values that say what it is about.
#[derive(Default)]
struct Parts {
    layers: Vec<NodeId>,
    fields: BTreeSet<(String, String)>,
    about: Vec<String>,
}

impl Parts {
    fn collect(&mut self, key: &str, value: &Value, about: &[&str]) {
        match value {
            Value::Array(all) => all.iter().for_each(|v| self.collect(key, v, about)),
            Value::Object(all) => all.iter().for_each(|(k, v)| {
                self.fields.insert((k.clone(), v.to_string()));
                self.collect(k, v, about);
            }),
            _ => {
                if let Some(id) = value.as_str().filter(|_| !PROSE.contains(&key)).and_then(|s| s.parse().ok()) {
                    self.layers.push(id);
                } else if about.contains(&key) {
                    self.about.push(format!("{key} {value}").to_lowercase());
                }
            }
        }
    }
}

/// A refusal nothing settled, by its zero-based step in the run's transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Refused {
    pub step: usize,
    /// The submission was refused over a problem that was not shown to be fixed. Else a change was
    /// refused, and no later step made it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub flagged: bool,
    /// What it was for: a run its agent goes on with can still make it.
    #[serde(default)]
    #[ts(skip)]
    pub change: Refusal,
    /// What has to be measured again, also after its agent went on with the run.
    #[serde(default, skip_serializing_if = "vangogh_lint::Rechecks::is_empty")]
    #[ts(skip)]
    pub problems: vangogh_lint::Rechecks,
}

/// The refused changes that no later step made in `doc`, the final design.
pub fn unmade(steps: &[Step], doc: &Doc) -> Vec<Refused> {
    let mut left: Vec<Refused> = vec![];
    for (step, s) in steps.iter().enumerate() {
        let Effect::Refused(change) = &s.effect else { continue };
        let Some(change) = change.left(&steps[step + 1..], doc) else { continue };
        // Refused again when tried again, it is still one change.
        if left.iter().all(|r| r.change != change) {
            left.push(Refused { step, flagged: false, change, problems: Default::default() });
        }
    }
    left
}

/// Whether the accepted submission shows that every problem found before is fixed or answered for.
pub(super) fn settled(steps: &[Step], report: Option<&Verification>) -> bool {
    let accepted = steps.iter().rev().find(|s| s.ok && s.tool == "finish").map(|s| &s.effect);
    let rules = report.and_then(|r| r.rules_stamp.as_ref());
    matches!(accepted, Some(Effect::Settled(stamp)) if Some(stamp) == rules)
}

/// The first submission refused over a problem that is not shown to be fixed.
pub(super) fn unsettled(steps: &[Step], report: Option<&Verification>) -> Option<Refused> {
    let flagged = |s: &Step| match &s.effect {
        Effect::Flagged(problems) => Some(problems.clone()),
        _ => None,
    };
    let step = steps.iter().position(|s| flagged(s).is_some()).filter(|_| !settled(steps, report))?;
    // Each refusal names every problem found so far.
    let problems = steps.iter().rev().find_map(flagged)?;
    Some(Refused { step, flagged: true, change: Refusal::default(), problems })
}
