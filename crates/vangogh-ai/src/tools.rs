//! Design tools for the model, generated from the command registry (so every UI action is
//! automatically an AI tool, with the same schema, validation, undo and attribution), plus a few
//! read-only and control tools.
//!
//! The model sees a small **core** set in every request — the read tools, `finish`, the commands
//! that make most calls ([`CORE_COMMANDS`]) — plus `find_commands` / `run_command`, which reach
//! every other registered command (`docs/research/ai-design-loop.md` § 3.5: all 80+ schemas were
//! ≈88k tokens re-read on every request). Every command stays callable; only what is *listed*
//! shrinks.

use crate::messages::ToolDef;
use serde_json::{Value, json};
use std::collections::HashMap;
use vangogh_commands::{CommandInfo, Registry};

#[derive(Debug, Clone, PartialEq)]
pub enum ToolTarget {
    Command(String),
    GetOutline,
    GetNode,
    GetGuidance,
    GetSnapshot,
    FindLayers,
    FindFonts,
    RunLint,
    GenerateCode,
    TrackWork,
    Finish,
    /// Search the registry's commands (`find_commands`).
    FindCommands,
    /// Run any registered command by name (`run_command`).
    RunCommand,
}

impl ToolTarget {
    /// Whether the tool only reads: it never changes the design.
    pub fn reads(&self) -> bool {
        matches!(
            self,
            Self::GetOutline
                | Self::GetNode
                | Self::GetGuidance
                | Self::GetSnapshot
                | Self::FindLayers
                | Self::FindFonts
                | Self::RunLint
                | Self::GenerateCode
                | Self::FindCommands
        )
    }
}

/// Commands listed as their own tools in every request: together with the read tools and
/// `finish`, the ones that made most calls in real runs (`node_replaceColor`, `node_setFill`,
/// `markup_apply` alone were ≈40 % of them) plus the plain edits around them. The rest are one
/// `find_commands` / `run_command` away.
pub const CORE_COMMANDS: &[&str] =
    &["markup.apply", "node.organize", "node.setFill", "node.replaceColor", "node.resize", "node.delete"];

/// vanGogh's own tools (not registry commands) a skill with a tool list may always use.
pub const READ_TOOLS: &[&str] = &[
    "get_outline",
    "get_node",
    "get_guidance",
    "get_snapshot",
    "find_layers",
    "find_fonts",
    "run_lint",
    "generate_code",
    "track_work",
    "finish",
];

pub struct Toolset {
    /// Every tool the agent can run: vanGogh's tools and one per registry command.
    pub defs: Vec<ToolDef>,
    targets: HashMap<String, ToolTarget>,
    /// The registry's commands, for `find_commands`.
    commands: Vec<CommandInfo>,
}

/// Tool names must match `^[a-zA-Z0-9_-]{1,64}$`: `node.setFill` → `node_setFill`.
pub fn tool_name(command: &str) -> String {
    command.replace('.', "_")
}

fn clean_schema(mut s: Value) -> Value {
    if let Some(o) = s.as_object_mut() {
        o.remove("$schema");
        o.remove("title");
    }
    s
}

impl Toolset {
    pub fn new(registry: &Registry) -> Toolset {
        let mut defs = vec![
            ToolDef {
                name: "get_outline".into(),
                description:
                    "Read the design as a JSX-like outline (ids, names, positions relative to the parent, sizes, \
                              fills, text). Use it before editing and to check your work."
                        .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "root": { "type": "string", "description": "Node id to start from (default: the run's scope)." },
                        "roots": { "type": "array", "items":{"type":"string"}, "minItems":1, "uniqueItems":true, "description":"Inspect related layers together in input order. Use instead of root." },
                        "view": {"type":"string","enum":["outline","compare","map"],"description":"compare shows properties differing from the first layer. map lists boards across pages and sections. Use offset to page."},
                        "ifRevision": {"type":"string","description":"For a previous multi-root, map or comparison read. Returns unchanged if its output is identical."},
                        "depth": { "type": "integer", "minimum": 0, "description": "Levels of children to include (default: all). A layer with a single child does not use a level, so wrapper chains don't hide the content." },
                        "offset": { "type": "integer", "minimum": 0, "description": "First direct child to include, zero based. Use the root and offset from an outline continuation." }
                    },
                    "additionalProperties": false
                }),
            },
            ToolDef {
                name: "get_node".into(),
                description: "Read one node as JSON. Large nodes return jsonPart strings. Append them in order, \
                    passing the same id and revision and setting offset to each nextOffset. When nextOffset is null, \
                    parse the joined string as JSON.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "offset": { "type": "integer", "minimum": 0, "description": "UTF-8 byte position from nextOffset." },
                        "revision": { "type": "string", "description": "Layer revision from the first page." }
                    },
                    "required": ["id"],
                    "additionalProperties": false
                }),
            },
            ToolDef {
                name: "get_guidance".into(),
                description: "Read the current project brief or approved decisions in this run’s scope. Filter decisions by text or ID. For long results append guidancePart pages using the same arguments and revision with offset set to nextOffset.".into(),
                input_schema: json!({"type":"object","properties":{
                    "section":{"type":"string","enum":["decisions","brief"],"default":"decisions"},
                    "query":{"type":"string"},
                    "offset":{"type":"integer","minimum":0},
                    "revision":{"type":"string"}
                },"additionalProperties":false}),
            },
            ToolDef {
                name: "get_snapshot".into(),
                description: "Inspect a layer on the current draft, including image fills. Marks add numbered badges and a legend. An identical view refers to its earlier PNG.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "node": { "type": "string", "description": "The screen, frame or layer to see." },
                        "crop": { "type":"string", "description":"Descendant layer ID. Render its region with the surrounding design, clipped to node." },
                        "padding": { "type":"number", "minimum":0, "description":"Context around crop in design pixels." },
                        "scale": { "type":"number", "exclusiveMinimum":0, "description":"Pixels per design unit. Defaults to 2, limited to 1024 pixels on the longest side." },
                        "marks": { "type": "boolean", "description": "Number the layers inside (set-of-marks)." },
                        "resend": { "type":"boolean", "description":"Send the PNG again if the earlier image is no longer in context." }
                    },
                    "required": ["node"],
                    "additionalProperties": false
                }),
            },
            ToolDef {
                name: "find_layers".into(),
                description: "Find layers by name, kind (\"screen\" = a frame on a page), text content, visibility \
                              or a CSS-like `selector` (structure, fonts, sizes, colors, auto layout, e.g. \
                              `Screen Text[fontSize<12]`, `Frame[autoLayout]:has(> Rect[fill=\"#1473E6\"])`), anywhere \
                              in the file or within one layer. Returns one line per match: id, kind, name and where it \
                              is."
                .into(),
                input_schema: clean_schema(serde_json::to_value(schemars::schema_for!(vangogh_doc::Query)).unwrap()),
            },
            crate::fonts::tool(),
            ToolDef {
                name: "run_lint".into(),
                description:
                    "Check the design against vanGogh's lint rules: text contrast, tap targets, spacing and type \
                              scales, clipped text, off-pixel geometry, empty layers, default names. Returns a health \
                              score and the problems, most severe first, each with the tool call that fixes it."
                        .into(),
                input_schema: crate::lint::input_schema(),
            },
            ToolDef {
                name: "generate_code".into(),
                description: "Generate code for a layer: html, tailwind, react (default), swiftui or compose, or \
                              ir (the UI IR as JSON: computed boxes, styles, layout) to see how the design \
                              translates to code. Read-only."
                    .into(),
                input_schema: crate::codegen::input_schema(),
            },
            ToolDef {
                name: "track_work".into(),
                description: "Record a measurable deliverable with id, expected and check; a declaration without a check is refused, so leave out deliverables a check cannot measure. Update it by ID: omitted fields are retained, and null removes a check field. Compare page-space boxes in target order, aligning to the first and measuring signed gaps between neighbors. With children, check each container’s visible direct children separately in document order. Any readable layer can be linked. Mismatches include actual values for repair. A requirement replaced while it fails still applies at completion.".into(),
                input_schema:json!({"type":"object","properties":{
                    "id":{"type":"string","pattern":"^[A-Za-z0-9_-]+$"},
                    "expected":{"type":"string","minLength":1},
                    "targets":{"type":"array","uniqueItems":true,"items":{"type":"string","pattern":"^(0|[1-9][0-9]*):(0|[1-9][0-9]*)$"}},
                    "check":{"type":"object","properties":{
                        "align":{"enum":["left","centerX","right","top","centerY","bottom","firstBaseline",null]},
                        "gapX":{"type":["number","null"]},"gapY":{"type":["number","null"]},
                        "count":{"type":["integer","null"],"minimum":0},"children":{"type":["boolean","null"]}
                    },"additionalProperties":false,"minProperties":1}
                },"required":["id"],"additionalProperties":false}),
            },
            ToolDef {
                name: "finish".into(),
                description: "Call exactly once when the task is done, in the same response as your last change \
                              (after it): vanGogh runs that change first and refuses this finish if the change fails, \
                              adds lint errors or leaves a deliverable you declared unmet, so you can fix it; list \
                              what you cannot finish in remaining. The summary is shown to the user next to your \
                              suggested changes, so write one clear sentence about what you changed and why."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "summary": { "type": "string" },
                        "remaining": {"type":"array","items":{"type":"string"},"description":"Specific deliverables still unfinished, including steering."},
                        "kept": {"type":"array","items":{"type":"object","properties":{"layers":{"type":"array","items":{"type":"string"}},"why":{"type":"string"}},"required":["layers","why"],"additionalProperties":false},"description":"Problems a refused finish listed that you leave on purpose: their layers, and why."},
                        "resolved": {"type":"array","items":{"type":"string"},"description":"Earlier open item IDs satisfied by this result or superseded by the user."}
                    },
                    "required": ["summary"],
                    "additionalProperties": false
                }),
            },
        ];
        // Commands vanGogh runs itself are not the AI's.
        let commands: Vec<CommandInfo> = registry.list().into_iter().filter(|c| !c.system).collect();
        defs.push(find_commands_def(&commands));
        defs.push(run_command_def());
        let mut targets: HashMap<String, ToolTarget> = HashMap::from([
            ("find_commands".into(), ToolTarget::FindCommands),
            ("run_command".into(), ToolTarget::RunCommand),
            ("get_outline".into(), ToolTarget::GetOutline),
            ("get_node".into(), ToolTarget::GetNode),
            ("get_guidance".into(), ToolTarget::GetGuidance),
            ("get_snapshot".into(), ToolTarget::GetSnapshot),
            ("find_layers".into(), ToolTarget::FindLayers),
            ("find_fonts".into(), ToolTarget::FindFonts),
            ("run_lint".into(), ToolTarget::RunLint),
            ("generate_code".into(), ToolTarget::GenerateCode),
            ("track_work".into(), ToolTarget::TrackWork),
            ("finish".into(), ToolTarget::Finish),
        ]);
        for c in &commands {
            let name = tool_name(&c.name);
            defs.push(ToolDef {
                name: name.clone(),
                description: format!("{}. {}", c.title, c.description),
                input_schema: clean_schema(c.args_schema.clone()),
            });
            targets.insert(name, ToolTarget::Command(c.name.clone()));
        }
        Toolset { defs, targets, commands }
    }

    pub fn target(&self, tool: &str) -> Option<&ToolTarget> {
        self.targets.get(tool)
    }

    /// The tools listed to the model. Without a skill (or with a skill that allows every tool):
    /// the core set plus `find_commands` / `run_command`. A skill with a tool list gets the read
    /// tools and its own tools, each listed directly (it never needs to search).
    pub fn model_defs(&self, skill: Option<&crate::skills::Skill>) -> Vec<ToolDef> {
        let core = |name: &str| match self.targets.get(name) {
            Some(ToolTarget::Command(c)) => CORE_COMMANDS.contains(&c.as_str()),
            Some(_) => true,
            None => false,
        };
        match skill {
            Some(s) if s.tools.is_some() => self.defs.iter().filter(|d| s.allows_tool(&d.name)).cloned().collect(),
            _ => self.defs.iter().filter(|d| core(&d.name)).cloned().collect(),
        }
    }

    /// Search the registry (`find_commands`).
    pub fn find_commands(&self, input: &Value) -> (bool, String) {
        match input.get("query").and_then(Value::as_str) {
            Some(q) if !q.trim().is_empty() => (true, find_commands(&self.commands, q)),
            _ => (false, "invalid_args: pass a query, e.g. {\"query\": \"stroke dash\"}".into()),
        }
    }

    /// A command's arguments as `find_commands` shows them, for an error that teaches the call.
    pub fn command_args(&self, command: &str) -> Option<String> {
        self.commands.iter().find(|c| c.name == command).map(|c| args_text(c, FULL_SCHEMA_CHARS))
    }
}

/// The `find_commands` tool: its description names every command, so the model knows what
/// exists without a search.
pub fn find_commands_def(commands: &[CommandInfo]) -> ToolDef {
    let others: Vec<String> =
        commands.iter().filter(|c| !CORE_COMMANDS.contains(&c.name.as_str())).map(|c| tool_name(&c.name)).collect();
    ToolDef {
        name: "find_commands".into(),
        description: format!(
            "Find the right command for an edit that the listed tools don't cover (strokes, effects, auto \
             layout, text styles and rich-text ranges, lists, links, booleans, masks, vectors, groups, \
             alignment, pages, export settings, components and instances, variables and styles, …). Returns the best matches with their arguments; run one \
             with run_command. Every command: {}.",
            others.join(", ")
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Keywords (\"stroke dash\", \"bold range\") or an exact command name for its full arguments." }
            },
            "required": ["query"],
            "additionalProperties": false
        }),
    }
}

/// The `run_command` tool.
pub fn run_command_def() -> ToolDef {
    ToolDef {
        name: "run_command".into(),
        description: "Run any vanGogh command by name (as find_commands lists it, e.g. node_setStroke) with its \
                      arguments. It is checked, scoped and staged for review exactly like the listed tools, and \
                      its result includes the same check."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "Command name, e.g. \"node_setStroke\" (or \"node.setStroke\")." },
                "args": { "type": "object", "description": "The command's arguments, as find_commands shows them." }
            },
            "required": ["command", "args"],
            "additionalProperties": false
        }),
    }
}

/// `run_command`'s `{command, args}` → the command's tool name and its arguments.
pub fn unwrap_run_command(input: &Value) -> Result<(String, Value), String> {
    let command = input.get("command").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty());
    let Some(command) = command else {
        return Err("invalid_args: run_command needs {\"command\": \"node_setStroke\", \"args\": {…}}".into());
    };
    let beside = input.as_object().is_some_and(|all| all.len() > 1);
    let args = input.get("args").cloned().unwrap_or_else(|| if beside { Value::Null } else { json!({}) });
    if !args.is_object() {
        return Err(format!("invalid_args: args must be an object of {command}'s arguments"));
    }
    Ok((tool_name(command), args))
}

/// How long a schema may be before `find_commands` shows a short form (on a keyword search).
const SHORT_SCHEMA_CHARS: usize = 2_500;
/// The longest schema it shows at all (asked by exact name).
const FULL_SCHEMA_CHARS: usize = 60_000;
/// Matches listed, and how many of them come with their arguments.
const MAX_MATCHES: usize = 8;
const WITH_ARGS: usize = 3;

/// Search commands by keywords (name, title, description), best first. An exact command name
/// returns just that command with its full arguments.
pub fn find_commands(commands: &[CommandInfo], query: &str) -> String {
    let q = query.trim();
    if let Some(c) = commands.iter().find(|c| c.name == q || tool_name(&c.name) == q) {
        return describe(c, FULL_SCHEMA_CHARS);
    }
    let words: Vec<String> =
        q.split(|ch: char| !ch.is_alphanumeric()).filter(|w| w.len() > 1).map(|w| w.to_lowercase()).collect();
    let mut scored: Vec<(usize, &CommandInfo)> = commands
        .iter()
        // The core commands are listed tools already.
        .filter(|c| !CORE_COMMANDS.contains(&c.name.as_str()))
        .map(|c| {
            let (name, title, desc) = (c.name.to_lowercase(), c.title.to_lowercase(), c.description.to_lowercase());
            let score = words
                .iter()
                .map(|w| {
                    let stem = w.trim_end_matches('s');
                    5 * usize::from(name.contains(stem))
                        + 3 * usize::from(title.contains(stem))
                        + usize::from(desc.contains(stem))
                })
                .sum::<usize>();
            (score, c)
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    if scored.is_empty() {
        return format!(
            "No command matches {q:?}. Try other words, or one of: {}",
            commands.iter().map(|c| tool_name(&c.name)).collect::<Vec<_>>().join(", ")
        );
    }
    let mut out = format!("Commands for {q:?}, best first (run one with run_command):");
    for (i, (_, c)) in scored.iter().take(MAX_MATCHES).enumerate() {
        out.push_str("\n\n");
        if i < WITH_ARGS {
            out.push_str(&describe(c, SHORT_SCHEMA_CHARS));
        } else {
            out.push_str(&format!("{} — {}: {}", tool_name(&c.name), c.title, first_sentence(&c.description)));
        }
    }
    out
}

fn describe(c: &CommandInfo, max_schema: usize) -> String {
    format!("{} — {}. {}\n{}", tool_name(&c.name), c.title, c.description, args_text(c, max_schema))
}

/// `args: {json schema}`, or for a schema longer than `max`, its top-level arguments with their
/// types and the way to get the rest.
fn args_text(c: &CommandInfo, max: usize) -> String {
    let schema = clean_schema(c.args_schema.clone());
    let full = serde_json::to_string(&schema).unwrap_or_default();
    if full.len() <= max {
        return format!("args: {full}");
    }
    let props = schema.get("properties").and_then(Value::as_object);
    let required: Vec<&str> =
        schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let list: Vec<String> = props
        .into_iter()
        .flatten()
        .map(|(k, v)| {
            let ty = v
                .get("type")
                .map(|t| t.to_string().replace('"', ""))
                .or_else(|| {
                    v.get("$ref").and_then(Value::as_str).map(|r| r.rsplit('/').next().unwrap_or(r).to_string())
                })
                .unwrap_or_else(|| "value".into());
            let req = if required.contains(&k.as_str()) { "" } else { "?" };
            let desc = v
                .get("description")
                .and_then(Value::as_str)
                .map(|d| format!(" — {}", first_sentence(d)))
                .unwrap_or_default();
            format!("  {k}{req}: {ty}{desc}")
        })
        .collect();
    format!(
        "args (short form; find_commands with query {:?} shows the full schema):\n{}",
        tool_name(&c.name),
        list.join("\n")
    )
}

fn first_sentence(s: &str) -> &str {
    let end = s.find(". ").map(|i| i + 1).unwrap_or(s.len());
    &s[..end.min(s.len())]
}
