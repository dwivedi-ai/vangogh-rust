//! The command registry.
//!
//! A command is a named, typed, documented action that turns arguments into a [`Transaction`].
//! Every way of editing a design — panels, shortcuts, the CLI, plugins and AI tools — goes
//! through here, so behavior, validation, undo and attribution are identical for all of them.
//!
//! Argument structs derive `JsonSchema`; their doc comments become the schema descriptions that
//! people (and models) read, so write them carefully.

mod arrange;
mod bindings;
mod boolean;
mod components;
mod create;
pub mod ds_names;
mod edit;
mod guides;
mod helpers;
mod image;
mod instances;
mod layout;
pub mod layout_markup;
pub mod library;
pub mod library_swap;
mod line;
pub mod markup;
mod mask;
mod overrides;
mod polygon;
mod property_order;
mod scale;
mod screen;
mod section;
mod styles;
mod text;
pub mod text_markup;
pub mod token_export;
pub mod tokens;
mod variable_order;
mod variables;
mod variants;
mod vector;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;
use vangogh_doc::{Actor, ChangeSummary, Doc, DocError, IdGen, Op, Transaction};
use vangogh_schema::NodeId;

/// Everything a command handler can see and use.
pub struct CommandCtx<'a> {
    pub doc: &'a Doc,
    pub ids: &'a mut IdGen,
    pub actor: Actor,
    /// File default available to this caller when creating text.
    pub default_font: Option<&'a str>,
}

impl<'a> CommandCtx<'a> {
    /// A caller with access to the entire document.
    pub fn new(doc: &'a Doc, ids: &'a mut IdGen, actor: Actor) -> Self {
        Self { doc, ids, actor, default_font: doc.document().default_font_family() }
    }

    /// A nested command sees the staged document with the original permissions.
    fn on<'b>(&'b mut self, doc: &'b Doc) -> CommandCtx<'b> {
        CommandCtx { doc, ids: self.ids, actor: self.actor.clone(), default_font: self.default_font }
    }
}

/// What a handler produces.
#[derive(Debug, Clone, Default)]
pub struct CommandOutput {
    pub ops: Vec<Op>,
    /// Transaction label; defaults to the command's title.
    pub label: Option<String>,
    /// Nodes that should be selected after the command (e.g. newly created ones).
    pub select: Option<Vec<NodeId>>,
    /// Things the caller should know although the command succeeded (e.g. an argument that was
    /// read leniently); the AI sees them in the tool result.
    pub warnings: Vec<String>,
    /// Frame whose inferred layout must preserve the existing boxes.
    pub preserve_geometry: Option<NodeId>,
    /// Geometry or spacing mode read when planning a conditional edit.
    pub spacing: Option<vangogh_doc::layout::SpacingCheck>,
    /// Only new, free boards without an authored position.
    pub placements: BTreeMap<NodeId, vangogh_doc::Placement>,
}

impl CommandOutput {
    pub fn ops(ops: Vec<Op>) -> Self {
        CommandOutput { ops, ..Default::default() }
    }

    /// One newly drawn layer, selected.
    pub fn layer(doc: &vangogh_doc::Doc, n: vangogh_schema::Node) -> Self {
        let id = n.id;
        let mut warnings = vec![];
        let op = helpers::create_layer(doc, n, &mut warnings);
        CommandOutput { warnings, ..Self::ops(vec![op]).select(vec![id]) }
    }

    pub fn select(mut self, ids: Vec<NodeId>) -> Self {
        self.select = Some(ids);
        self
    }

    pub fn beside(mut self, id: NodeId, source: NodeId, gap: f64) -> Self {
        self.placements.insert(id, vangogh_doc::Placement::beside(source, gap));
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[error("{code}: {message}")]
pub struct CommandError {
    pub code: String,
    pub message: String,
    /// Only a failure to decode the command's outer arguments warrants
    /// showing their schema. Handler diagnostics describe the input itself.
    #[serde(skip)]
    #[ts(skip)]
    pub needs_schema: bool,
}

impl CommandError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        CommandError { code: code.into(), message: message.into(), needs_schema: false }
    }
    pub fn not_found(id: NodeId) -> Self {
        Self::new("not_found", format!("node {id} does not exist"))
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_args", message)
    }
}

impl From<DocError> for CommandError {
    fn from(e: DocError) -> Self {
        CommandError { code: e.code, message: e.message, needs_schema: false }
    }
}

pub type CommandResult = Result<CommandOutput, CommandError>;

type Handler = Box<dyn Fn(&mut CommandCtx, serde_json::Value) -> CommandResult + Send + Sync>;

struct Spec {
    /// Run by vanGogh itself only (never offered to an AI or listed for people).
    system: bool,
    title: &'static str,
    description: &'static str,
    args_schema: serde_json::Value,
    handler: Handler,
}

/// Public description of a command (for `/api/commands`, the command palette and AI tools).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommandInfo {
    pub name: String,
    pub title: String,
    pub description: String,
    #[ts(type = "unknown")]
    pub args_schema: serde_json::Value,
    /// Run by vanGogh itself (e.g. vanGogh Lens adding captured screens): not an AI tool, not listed
    /// for people (the command palette, MCP); still a registered, logged, undoable command.
    #[serde(default)]
    pub system: bool,
}

/// The result of running a command against a document.
#[derive(Debug, Clone)]
pub struct Executed {
    direct: usize,
    pub tx: Transaction,
    pub select: Option<Vec<NodeId>>,
    pub warnings: Vec<String>,
}

impl Executed {
    /// Includes every caller-supplied write and any generated property
    /// propagation. The suffix only records which child fields were overridden.
    pub fn scope_ops(&self) -> &[Op] {
        &self.tx.ops[..self.direct]
    }
}

pub struct Registry {
    commands: BTreeMap<&'static str, Spec>,
}

impl Registry {
    pub fn empty() -> Registry {
        Registry { commands: BTreeMap::new() }
    }

    /// All built-in commands.
    pub fn standard() -> Registry {
        // Auto layout measures text with the same engine that draws it.
        vangogh_render::measure_layout();
        let mut r = Registry::empty();
        create::register(&mut r);
        edit::register(&mut r);
        arrange::register(&mut r);
        screen::register(&mut r);
        text::register(&mut r);
        line::register(&mut r);
        polygon::register(&mut r);
        vector::register(&mut r);
        image::register(&mut r);
        boolean::register(&mut r);
        mask::register(&mut r);
        scale::register(&mut r);
        layout::register(&mut r);
        markup::register(&mut r);
        guides::register(&mut r);
        section::register(&mut r);
        variables::register(&mut r);
        tokens::register(&mut r);
        styles::register(&mut r);
        components::register(&mut r);
        instances::register(&mut r);
        variants::register(&mut r);
        library::register(&mut r);
        library_swap::register(&mut r);
        variable_order::register(&mut r);
        property_order::register(&mut r);
        r
    }

    /// Register a typed command. `A`'s JSON Schema becomes the documented argument shape.
    pub fn register<A, F>(&mut self, name: &'static str, title: &'static str, description: &'static str, f: F)
    where
        A: DeserializeOwned + JsonSchema + 'static,
        F: Fn(&mut CommandCtx, A) -> CommandResult + Send + Sync + 'static,
    {
        self.add(false, name, title, description, f);
    }

    /// [`Registry::register`] for a command vanGogh itself runs (see [`CommandInfo::system`]).
    pub fn register_system<A, F>(&mut self, name: &'static str, title: &'static str, description: &'static str, f: F)
    where
        A: DeserializeOwned + JsonSchema + 'static,
        F: Fn(&mut CommandCtx, A) -> CommandResult + Send + Sync + 'static,
    {
        self.add(true, name, title, description, f);
    }

    fn add<A, F>(&mut self, system: bool, name: &'static str, title: &'static str, description: &'static str, f: F)
    where
        A: DeserializeOwned + JsonSchema + 'static,
        F: Fn(&mut CommandCtx, A) -> CommandResult + Send + Sync + 'static,
    {
        let schema = serde_json::to_value(schemars::schema_for!(A)).expect("schema serializes");
        let handler: Handler = Box::new(move |ctx, args| {
            let args = if args.is_null() { serde_json::json!({}) } else { args };
            let parsed: A = serde_json::from_value(args).map_err(|e| CommandError {
                needs_schema: true,
                ..CommandError::invalid(format!("invalid arguments for {name}: {e}"))
            })?;
            f(ctx, parsed)
        });
        let prev = self.commands.insert(name, Spec { system, title, description, args_schema: schema, handler });
        assert!(prev.is_none(), "command {name} registered twice");
    }

    pub fn contains(&self, name: &str) -> bool {
        self.commands.contains_key(name)
    }

    pub fn list(&self) -> Vec<CommandInfo> {
        self.commands
            .iter()
            .map(|(name, s)| CommandInfo {
                name: (*name).into(),
                title: s.title.into(),
                description: s.description.into(),
                args_schema: s.args_schema.clone(),
                system: s.system,
            })
            .collect()
    }

    /// Build the transaction for a command without applying it.
    pub fn plan(&self, ctx: &mut CommandCtx, name: &str, args: serde_json::Value) -> Result<Executed, CommandError> {
        let spec = self
            .commands
            .get(name)
            .ok_or_else(|| CommandError::new("unknown_command", format!("no command named {name:?}")))?;
        // The one choke point every path goes through (sockets, REST, AI tools, MCP, the CLI):
        // a system command runs for vanGogh itself only, never for a person, agent or plugin.
        if spec.system && ctx.actor != Actor::System {
            return Err(CommandError::new(
                "not_allowed",
                format!("{name} is run by vanGogh itself, not by people or agents"),
            ));
        }
        let mut out = (spec.handler)(ctx, args)?;
        bindings::reconcile(ctx.doc, &mut out.ops);
        variants::reconcile_names(ctx.doc, &mut out.ops);
        let mut recorded = BTreeMap::new();
        let direct = overrides::record(ctx.doc, &mut out.ops, &mut recorded)?;
        if out.ops.is_empty() {
            return Err(CommandError::new("no_op", format!("{name} would not change anything")));
        }
        let label = out.label.unwrap_or_else(|| spec.title.to_string());
        let mut tx = Transaction::new(out.ops, ctx.actor.clone(), label);
        tx.preserve_geometry = out.preserve_geometry;
        tx.spacing = out.spacing;
        tx.placements = out.placements;
        tx.recorded_overrides = (!recorded.is_empty()).then_some((direct, recorded));
        Ok(Executed { direct, tx, select: out.select, warnings: out.warnings })
    }

    /// Plan and apply a command. On error the document is unchanged.
    pub fn exec(
        &self,
        doc: &mut Doc,
        ids: &mut IdGen,
        actor: Actor,
        name: &str,
        args: serde_json::Value,
    ) -> Result<(vangogh_doc::Applied, Option<Vec<NodeId>>), CommandError> {
        let planned = self.plan(&mut CommandCtx::new(doc, ids, actor), name, args)?;
        let applied = doc.apply(planned.tx)?;
        Ok((applied, planned.select))
    }

    /// Validate a command fully (including applying it to a scratch copy) without changing `doc`.
    pub fn dry_run(
        &self,
        doc: &Doc,
        ids: &mut IdGen,
        actor: Actor,
        name: &str,
        args: serde_json::Value,
    ) -> Result<(Transaction, ChangeSummary), CommandError> {
        let planned = self.plan(&mut CommandCtx::new(doc, ids, actor), name, args)?;
        let mut scratch = doc.clone();
        let applied = scratch.apply(planned.tx)?;
        Ok((applied.tx, applied.changes))
    }
}

#[cfg(test)]
mod tests;
