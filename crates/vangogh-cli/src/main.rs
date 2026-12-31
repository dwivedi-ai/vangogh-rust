//! `vangogh` — headless access to vanGogh design files.

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_schema::{NodeId, NodeKind, ROOT_ID};

mod adapters;
mod script;

/// Session number the CLI mints node ids with. Distinct from the server's (which start at 1).
const CLI_SESSION: u32 = 900_000;

#[derive(Parser)]
#[command(name = "vangogh", version, about = "Create, inspect and edit vanGogh design files from the terminal.")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create a new, empty design file.
    New {
        file: PathBuf,
        /// Name of the first page.
        #[arg(long, default_value = "Page 1")]
        page: String,
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },
    /// Check that a file loads and is structurally valid.
    Validate { file: PathBuf },
    /// Print the layer tree.
    Tree { file: PathBuf },
    /// Render layers to a PNG, JPG or PDF with the Skia renderer (the same drawing as the editor
    /// canvas). PDFs are vector, one page per layer.
    Render {
        file: PathBuf,
        /// Output file (.png, .jpg or .pdf).
        out: PathBuf,
        /// Layers to render, bottom first (default: every layer on the first page).
        #[arg(long = "node")]
        nodes: Vec<NodeId>,
        /// Register the fonts a directory's fonts.json lists first.
        #[arg(long)]
        fonts: Option<PathBuf>,
        /// Pixel density, e.g. 2 for @2x.
        #[arg(long, default_value_t = 1.0)]
        scale: f32,
    },
    /// Find layers by selector, name, kind, text or visibility (one per line: id, kind, name).
    Find {
        file: PathBuf,
        /// CSS-like selector, e.g. 'Screen > Frame[autoLayout] Text[fontSize<12]' (see vangogh_doc::Selector).
        selector: Option<String>,
        /// Name contains (case-insensitive).
        #[arg(long)]
        name: Option<String>,
        /// page, screen, frame, group, rectangle, ellipse, text, line, polygon or star.
        #[arg(long)]
        kind: Option<String>,
        /// Text content contains (case-insensitive).
        #[arg(long)]
        text: Option<String>,
        /// Only inside this layer or page id.
        #[arg(long)]
        within: Option<String>,
        /// Where used: only layers that use this component, variable, style or collection id.
        #[arg(long)]
        uses: Option<String>,
        /// Only hidden layers.
        #[arg(long, conflicts_with = "visible")]
        hidden: bool,
        /// Only visible layers.
        #[arg(long)]
        visible: bool,
        #[arg(long)]
        limit: Option<usize>,
        /// Print ids as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Check a file against the design lint rules (contrast, tap targets, spacing and type scales,
    /// clipped text, …). Exits with an error when there are error-level findings. Uses the project's
    /// `.vangogh/config/lint.json` next to the file, or --config.
    Lint {
        file: PathBuf,
        /// Only these layers (screens, frames, any layer); default: the whole file.
        #[arg(long = "scope")]
        scope: Vec<NodeId>,
        /// Lint rules (lint.json) to use instead of the project's.
        #[arg(long)]
        config: Option<PathBuf>,
        /// Print the report (findings + summary) as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Generate code for a layer: html, tailwind, react, swiftui, compose, or ir (the UI IR as JSON).
    /// Prints it, or writes its files into --out.
    Codegen {
        file: PathBuf,
        node: NodeId,
        #[arg(long, default_value = "react")]
        target: String,
        /// Write the files here instead of printing them.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Options as JSON, e.g. '{"componentName":"Login","nodeIds":true}'.
        #[arg(long)]
        options: Option<String>,
    },
    /// Run a command on a file and save it. ARGS is JSON, e.g. '{"device":"phone"}'.
    Exec {
        file: PathBuf,
        command: String,
        #[arg(default_value = "{}")]
        args: String,
        /// Validate and print the resulting ops without saving.
        #[arg(long)]
        dry_run: bool,
    },
    /// Build a design file from a `.vangogh-script` (commands, markup, design-system commands; see
    /// `script.rs`) and save it to OUT. The same script always makes the same bytes.
    Script { script: PathBuf, out: PathBuf },
    /// How much of a file comes from its design system: library share, bound colours, lint
    /// health and detached instances (`vangogh_lint::ds_metrics`; the P5 exit measures). Exits with
    /// an error when lint finds errors.
    DsCheck {
        file: PathBuf,
        /// Only these layers (screens, frames); default: every page.
        #[arg(long)]
        scope: Vec<NodeId>,
        /// Register the fonts a directory's fonts.json lists first (text is measured with them).
        #[arg(long)]
        fonts: Option<PathBuf>,
        /// Print the numbers as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Import or export design tokens (a file's variables, and its text/effect/colour styles).
    Tokens {
        #[command(subcommand)]
        cmd: TokensCmd,
    },
    /// List available commands (`--json` for names, descriptions and argument schemas).
    Commands {
        #[arg(long)]
        json: bool,
    },
    /// Print the JSON Schema of the document format.
    Schema,
    /// Print the constants the web mirrors (device presets, limits, list metrics) as JSON.
    Constants,
    /// Run AI evals (built-in, or the given .json cases / folders) and report what passed.
    /// Choose an installed runtime with --provider. Use --baseline to compare a saved report.
    Eval {
        /// Eval case files or folders of them. Default: the built-in suite.
        paths: Vec<PathBuf>,
        #[command(flatten)]
        runtime: adapters::Options,
        /// Only cases whose name contains this.
        #[arg(long)]
        only: Option<String>,
        /// Runs of each case.
        #[arg(long, default_value_t = 1)]
        repeat: usize,
        /// Save the report (summaries and every run) as JSON.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Compare with a report saved by `--out`.
        #[arg(long)]
        baseline: Option<PathBuf>,
        /// Print results as JSON.
        #[arg(long)]
        json: bool,
        /// Exit with an error when fewer than this share of runs pass (0–1).
        #[arg(long, default_value_t = 0.8)]
        min_pass: f64,
    },
    /// Ask the AI to change a file. Changes are staged as a suggestion and shown; `--apply` saves them.
    Ai {
        file: PathBuf,
        prompt: String,
        #[command(flatten)]
        runtime: adapters::Options,
        /// Limit changes to these layers (repeatable). Default: the whole file.
        #[arg(long = "scope")]
        scope: Vec<String>,
        /// Accept the suggestion and save the file.
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Subcommand)]
enum TokensCmd {
    /// Write the file's variables as a token file (stdout, or --out).
    Export {
        file: PathBuf,
        /// dtcg, figma, css, tailwind4, tailwind3, swift or compose.
        #[arg(long, default_value = "dtcg")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
        /// SwiftUI / Compose: a collection's mode, by name (`--mode Theme=Dark`; repeatable).
        #[arg(long = "mode")]
        modes: Vec<String>,
    },
    /// Add a token file's tokens to the file as new collections (one undoable change). A DTCG
    /// file per mode is given as `COLLECTION/MODE=PATH`, a collection's first file its default
    /// mode; otherwise one PATH (format from its contents: .css is CSS / Tailwind v4, JSON with
    /// `variableCollections` is Figma's variables JSON, other JSON is DTCG).
    Import { file: PathBuf, tokens: Vec<String> },
}

fn tokens(cmd: TokensCmd) -> Result<()> {
    use vangogh_commands::token_export::{TokenFormat, write};
    match cmd {
        TokensCmd::Export { file, format, out: path, modes } => {
            let doc = vangogh_io::load(&file)?;
            let format: TokenFormat =
                serde_json::from_value(serde_json::Value::String(format.clone())).with_context(|| {
                    format!("unknown format {format:?} (dtcg, figma, css, tailwind4, tailwind3, swift, compose)")
                })?;
            let mut selection = vangogh_tokens::ModeSelection::new();
            for m in &modes {
                let (col, mode) = m.split_once('=').with_context(|| format!("--mode {m:?}: use COLLECTION=MODE"))?;
                let c = vangogh_commands::token_export::definitions(&doc, NodeKind::VariableCollection)
                    .into_iter()
                    .find(|c| c.name == col)
                    .with_context(|| format!("no collection named {col:?}"))?;
                let data = c.variable_collection.as_deref().expect("collections have data");
                let mode = data
                    .modes
                    .iter()
                    .find(|x| x.name == mode)
                    .with_context(|| format!("{col} has no mode {mode:?}"))?;
                selection.insert(c.id.to_string(), mode.mode_id.to_string());
            }
            let (text, warnings) =
                write(&doc, format, &selection).map_err(|e| anyhow::anyhow!(vangogh_tokens::join_errors(&e)))?;
            for w in warnings {
                eprintln!("warning: {w}");
            }
            match path {
                Some(p) => std::fs::write(&p, text).with_context(|| p.display().to_string())?,
                None => out(text.trim_end())?,
            }
        }
        TokensCmd::Import { file, tokens } => {
            let read = |p: &str| std::fs::read_to_string(p).with_context(|| p.to_string());
            let args = match &tokens[..] {
                [] => bail!("give a token file (or COLLECTION/MODE=PATH per DTCG mode file)"),
                [one] if !one.contains('=') => {
                    let text = read(one)?;
                    let format = if one.ends_with(".css") {
                        "css"
                    } else if text.contains("\"variableCollections\"") {
                        "figma"
                    } else {
                        "dtcg"
                    };
                    serde_json::json!({ "format": format, "text": text })
                }
                many => {
                    let mut files = vec![];
                    for t in many {
                        let (at, path) =
                            t.split_once('=').with_context(|| format!("{t:?}: use COLLECTION/MODE=PATH"))?;
                        let (collection, mode) =
                            at.split_once('/').with_context(|| format!("{t:?}: use COLLECTION/MODE=PATH"))?;
                        files.push(serde_json::json!({ "collection": collection, "mode": mode, "json": read(path)? }));
                    }
                    serde_json::json!({ "format": "dtcg", "files": files })
                }
            };
            let (mut doc, carried) = vangogh_io::load_with_images(&file)?;
            let mut ids = IdGen::for_session(CLI_SESSION, &doc);
            let actor = Actor::User { id: "cli".into() };
            let planned = Registry::standard().plan(
                &mut vangogh_commands::CommandCtx::new(&doc, &mut ids, actor),
                "variable.import",
                args,
            )?;
            for w in &planned.warnings {
                eprintln!("warning: {w}");
            }
            let applied = doc.apply(planned.tx)?;
            vangogh_io::save_with_images(&file, doc.document(), &carried)?;
            println!("{}", applied.tx.label);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        // `vangogh commands | head` closes the pipe early; that's not an error.
        Err(e) if is_broken_pipe(&e) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn is_broken_pipe(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe))
}

/// `println!` panics when stdout is closed; write through this instead for long outputs.
fn out(line: impl std::fmt::Display) -> Result<()> {
    use std::io::Write;
    writeln!(std::io::stdout().lock(), "{line}")?;
    Ok(())
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::New { file, page, force } => {
            if file.exists() && !force {
                bail!("{} already exists (use --force to overwrite)", file.display());
            }
            vangogh_io::save(&file, Doc::new_with_page(&page).document())?;
            println!("created {}", file.display());
        }
        Cmd::Codegen { file, node, target, out: dir, options } => {
            let doc = vangogh_io::load(&file)?;
            let target: vangogh_codegen::Target = target.parse()?;
            let opts: vangogh_codegen::Options = match options {
                Some(json) => serde_json::from_str(&json).context("--options")?,
                None => vangogh_codegen::Options::default(),
            };
            // Text is measured and cut to lines as the canvas does.
            vangogh_render::measure_layout();
            let ir = vangogh_codegen::lower(doc.document(), node, &vangogh_codegen::DocProvider)?;
            match dir {
                Some(dir) => {
                    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
                    for f in vangogh_codegen::emit_files(&ir, target, &opts) {
                        let path = dir.join(&f.path);
                        std::fs::write(&path, &f.contents).with_context(|| format!("writing {}", path.display()))?;
                        println!("wrote {}", path.display());
                    }
                }
                None => out(vangogh_codegen::emit(&ir, target, &opts))?,
            }
        }
        Cmd::Lint { file, scope, config, json } => {
            let doc = vangogh_io::load(&file)?;
            for id in &scope {
                anyhow::ensure!(doc.get(*id).is_some(), "--scope: no layer {id}");
            }
            let project_config = file.parent().map(|d| d.join(".vangogh/config/lint.json")).filter(|p| p.exists());
            let config = match config.or(project_config) {
                Some(path) => {
                    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
                    vangogh_lint::Config::from_json(&text).with_context(|| format!("{}", path.display()))?
                }
                None => vangogh_lint::Config::default(),
            };
            let scope = (!scope.is_empty()).then_some(scope);
            let report = vangogh_lint::lint_report(&doc, scope.as_deref(), &config, &());
            if json {
                out(serde_json::to_string_pretty(&report)?)?;
            } else {
                for f in &report.findings {
                    let name = doc.get(f.node_id).map(|n| n.name.as_str()).unwrap_or("");
                    out(format!("{:<8} {:<34} {} “{name}”: {}", f.severity.as_str(), f.rule, f.node_id, f.message))?;
                    if let Some(fix) = f.fix.as_ref().filter(|x| x.available) {
                        out(format!("{:<8} fix: {} {}", "", fix.command, fix.args))?;
                    }
                }
                let s = &report.summary;
                out(format!(
                    "health {}/100 · {} errors, {} warnings, {} notes in {} layers ({} fixable)",
                    s.score, s.errors, s.warnings, s.infos, s.nodes_checked, s.fixable
                ))?;
            }
            if report.summary.errors > 0 {
                bail!("{} lint error(s)", report.summary.errors);
            }
        }
        Cmd::Validate { file } => {
            let (doc, _) = vangogh_io::load_with_images(&file)?;
            let screens = doc.document().nodes.keys().filter(|id| doc.is_screen(**id)).count();
            println!("ok: {} nodes, {} pages, {} screens", doc.len(), doc.pages().len(), screens);
        }
        Cmd::Tree { file } => {
            let doc = vangogh_io::load(&file)?;
            print_tree(&doc, ROOT_ID, 0);
        }
        Cmd::Render { file, out, nodes, fonts, scale } => {
            if let Some(dir) = &fonts {
                script::register_fonts(dir)?;
            }
            let (doc, carried) = vangogh_io::load_with_images(&file)?;
            anyhow::ensure!(scale.is_finite() && (0.01..=8.0).contains(&scale), "scale must be between 0.01 and 8");
            for id in &nodes {
                anyhow::ensure!(doc.get(*id).is_some_and(|n| n.kind.is_scene()), "{id} is not a layer in this file");
            }
            let ids = if nodes.is_empty() { doc.children(doc.pages()[0]).to_vec() } else { nodes };
            let ext = out.extension().and_then(|e| e.to_str()).map(str::to_lowercase);
            // Prefer verified embedded images, then the project's immutable revisions.
            let blobs = file.parent().unwrap_or(std::path::Path::new(".")).join(".vangogh").join("blobs");
            let images =
                vangogh_render::BlobDir::with_reader(blobs, vangogh_store::fs::read_image).with_carried(carried.into());
            let bytes = if ext.as_deref() == Some("pdf") {
                let title = file.file_stem().and_then(|s| s.to_str()).unwrap_or("vanGogh");
                vangogh_render::render_pdf_with(&doc, &images, &ids, title)?
            } else {
                let format = match ext.as_deref() {
                    Some("jpg" | "jpeg") => vangogh_render::ImageFormat::Jpg,
                    Some("png") | None => vangogh_render::ImageFormat::Png,
                    Some(other) => anyhow::bail!("can't write .{other} files; use .png, .jpg or .pdf"),
                };
                vangogh_render::render_with(&doc, &images, &ids, scale, format)?
            };
            if let Some((hash, reason)) = images.first_error() {
                bail!("Cannot render. Image {hash} {reason}. Restore its original revision or replace its fill.");
            }
            vangogh_io::write_atomic(&out, &bytes)?;
            println!("{} ({} bytes)", out.display(), bytes.len());
        }
        Cmd::Find { file, selector, name, kind, text, within, uses, hidden, visible, limit, json } => {
            let doc = vangogh_io::load(&file)?;
            let q = vangogh_doc::Query {
                selector,
                name,
                kind: kind
                    .map(|k| serde_json::from_value(serde_json::Value::String(k.to_lowercase())))
                    .transpose()
                    .context(
                        "--kind must be page, screen, frame, group, rectangle, ellipse, text, line, polygon or star",
                    )?,
                text,
                within: within
                    .map(|w| w.parse())
                    .transpose()
                    .map_err(|_| anyhow::anyhow!("--within must be a node id like 1:2"))?,
                uses: uses
                    .map(|w| w.parse())
                    .transpose()
                    .map_err(|_| anyhow::anyhow!("--uses must be a node id like 1:2"))?,
                visible: if hidden {
                    Some(false)
                } else if visible {
                    Some(true)
                } else {
                    None
                },
                limit,
            };
            let hits = doc.query(&q)?;
            if json {
                println!("{}", serde_json::to_string(&hits.iter().map(NodeId::to_string).collect::<Vec<_>>())?);
            } else {
                for id in hits {
                    let n = doc.get(id).unwrap();
                    let kind =
                        if doc.is_screen(id) { "screen".to_string() } else { format!("{:?}", n.kind).to_lowercase() };
                    println!("{id}\t{kind}\t{}", n.name);
                }
            }
        }
        Cmd::Exec { file, command, args, dry_run } => {
            let (mut doc, carried) = vangogh_io::load_with_images(&file)?;
            let args: serde_json::Value = serde_json::from_str(&args).context("ARGS must be valid JSON")?;
            let mut ids = IdGen::for_session(CLI_SESSION, &doc);
            let registry = Registry::standard();
            let actor = Actor::User { id: "cli".into() };
            if dry_run {
                let (tx, changes) = registry.dry_run(&doc, &mut ids, actor, &command, args)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({ "ops": tx.ops, "changes": changes }))?
                );
                return Ok(());
            }
            let (applied, select) = registry.exec(&mut doc, &mut ids, actor, &command, args)?;
            vangogh_io::save_with_images(&file, doc.document(), &carried)?;
            let created: Vec<String> = select.unwrap_or_default().iter().map(NodeId::to_string).collect();
            println!(
                "{} ({} ops){}",
                applied.tx.label,
                applied.tx.ops.len(),
                if created.is_empty() { String::new() } else { format!(" → {}", created.join(", ")) }
            );
        }
        Cmd::Script { script: path, out: dest } => {
            let started = std::time::Instant::now();
            let made = script::run(&path, CLI_SESSION)?;
            made.doc.check_invariants().map_err(|e| anyhow::anyhow!("the script made an invalid file: {e}"))?;
            vangogh_io::save_with_images(&dest, made.doc.document(), &made.carried)?;
            println!(
                "{} ({} commands, {} nodes, {:.1} s)",
                dest.display(),
                made.commands,
                made.doc.len(),
                started.elapsed().as_secs_f64()
            );
        }
        Cmd::DsCheck { file, scope, fonts, json } => ds_check(&file, &scope, fonts.as_deref(), json)?,
        Cmd::Tokens { cmd } => tokens(cmd)?,
        Cmd::Commands { json } => {
            let list = Registry::standard().list();
            if json {
                out(serde_json::to_string_pretty(&list)?)?;
            } else {
                let width = list.iter().map(|c| c.name.len()).max().unwrap_or(0);
                for c in list {
                    out(format_args!("{:width$}  {}", c.name, c.description))?;
                }
            }
        }
        Cmd::Ai { file, prompt, runtime, scope, apply } => {
            let (provider, model) = runtime.open()?;
            ai(file, prompt, provider, model, scope, apply)?;
        }
        Cmd::Eval { paths, runtime, only, repeat, out, baseline, json, min_pass } => {
            eval(paths, runtime, EvalOptions { only, repeat, out, baseline, json, min_pass })?;
        }
        Cmd::Schema => {
            out(serde_json::to_string_pretty(&schemars::schema_for!(vangogh_schema::Document))?)?;
        }
        Cmd::Constants => {
            out(serde_json::to_string_pretty(&constants())?)?;
        }
    }
    Ok(())
}

/// `vangogh ds-check`: the design-system numbers of a file (or of `scope`).
fn ds_check(file: &std::path::Path, scope: &[NodeId], fonts: Option<&std::path::Path>, json: bool) -> Result<()> {
    if let Some(dir) = fonts {
        script::register_fonts(dir)?;
    }
    let doc = vangogh_io::load(file)?;
    for id in scope {
        anyhow::ensure!(doc.get(*id).is_some(), "--scope: no layer {id}");
    }
    let scope = (!scope.is_empty()).then_some(scope);
    let m = vangogh_lint::ds_metrics(&doc, scope);
    let report =
        vangogh_lint::lint_report(&doc, scope, &vangogh_lint::Config::default(), &vangogh_ai::lint::LintProvider);
    let s = &report.summary;
    if json {
        out(serde_json::to_string_pretty(&serde_json::json!({
            "libraryShare": m.library_share(),
            "componentShare": m.component_share(),
            "boundColorShare": m.bound_color_share(),
            "metrics": m,
            "lint": { "score": s.score, "errors": s.errors, "warnings": s.warnings, "infos": s.infos },
        }))?)?;
    } else {
        let pct = |x: f64| format!("{:.1} %", x * 100.0);
        out(format!(
            "library share   {} ({} of {} layers; component share {})",
            pct(m.library_share()),
            m.library_layers,
            m.layers,
            pct(m.component_share())
        ))?;
        out(format!(
            "bound colours   {} ({} of {} solid paints)",
            pct(m.bound_color_share()),
            m.bound_paints,
            m.solid_paints
        ))?;
        out(format!(
            "lint            health {}/100 · {} errors, {} warnings, {} notes",
            s.score, s.errors, s.warnings, s.infos
        ))?;
        out(format!("detached        {}", m.detached))?;
        for u in m.unbound_paints.iter().take(20) {
            let name = doc.get(u.node_id).map(|n| n.name.as_str()).unwrap_or("");
            out(format!("  unbound {} “{name}” {}", u.node_id, u.property))?;
        }
    }
    if s.errors > 0 {
        bail!("{} lint error(s)", s.errors);
    }
    Ok(())
}

/// What `packages/engine/contracts/constants.json` holds (`scripts/gen-contracts.sh`): the
/// values the web would otherwise copy by hand (H1 D10).
fn constants() -> serde_json::Value {
    use vangogh_schema::{node, paint, text};
    serde_json::json!({
        "devicePresets": vangogh_schema::DEVICE_PRESETS,
        "bundledFontFamily": text::BUNDLED_FONT_FAMILY,
        "listBullets": vangogh_render::LIST_BULLETS,
        "romanMarkers": vangogh_render::ROMAN_MARKERS,
        "maxStrokePx": node::MAX_STROKE_PX,
        "maxVertexRadius": vangogh_schema::MAX_VERTEX_RADIUS,
        "minTileScale": paint::MIN_TILE_SCALE,
        "maxTileScale": paint::MAX_TILE_SCALE,
        "maxPaints": node::MAX_PAINTS,
        "maxTextLen": text::MAX_TEXT_LEN,
        "maxTextRuns": text::MAX_TEXT_RUNS,
        "maxFontSize": text::MAX_FONT_SIZE,
        "maxFontWeight": text::MAX_FONT_WEIGHT,
        "maxFontFamilyBytes": text::MAX_FONT_FAMILY_BYTES,
        "maxLetterSpacing": text::MAX_LETTER_SPACING,
        "maxTextSpacing": text::MAX_TEXT_SPACING,
        "maxLines": text::MAX_LINES,
        "maxLinkBytes": text::MAX_LINK_BYTES,
        "maxFeatures": text::MAX_FEATURES,
        "maxFeatureValue": text::MAX_FEATURE_VALUE,
        "linkPrefixes": text::LINK_PREFIXES,
        "listIndentEm": vangogh_render::LIST_INDENT_EM,
        "listGapEm": vangogh_render::LIST_GAP_EM,
        "maxListIndent": vangogh_schema::MAX_LIST_INDENT,
        "maxEffectPx": vangogh_schema::MAX_EFFECT_PX,
        "maxLayoutPx": vangogh_schema::MAX_LAYOUT_PX,
        "starInnerRadius": vangogh_schema::STAR_INNER_RADIUS,
        "polygonPointsMin": vangogh_schema::POLYGON_POINTS_MIN,
        "polygonPointsMax": vangogh_schema::POLYGON_POINTS_MAX,
    })
}

fn ai(
    file: PathBuf,
    prompt: String,
    provider: vangogh_ai::Provider,
    model: String,
    scope: Vec<String>,
    apply: bool,
) -> Result<()> {
    use std::io::Write;
    use vangogh_ai::{Agent, RunConfig, RunEvent, Stop, Toolset};
    let (mut doc, carried) = vangogh_io::load_with_images(&file)?;
    let scope: Vec<NodeId> = scope.iter().map(|s| s.parse()).collect::<Result<_, _>>()?;
    for id in &scope {
        if doc.get(*id).is_none() {
            bail!("scope node {id} does not exist");
        }
    }
    let registry = Registry::standard();
    let tools = Toolset::new(&registry);
    let carried = std::sync::Arc::new(carried);
    let mut cfg = RunConfig::new(model);
    cfg.blobs = Some(file.parent().unwrap_or(std::path::Path::new(".")).join(".vangogh").join("blobs"));
    cfg.blob_reader = Some(vangogh_store::fs::read_image);
    cfg.carried = Some(carried.clone());
    cfg.write_scope = scope;
    let mut draft = vangogh_doc::Draft::new(&doc);
    let mut ids = IdGen::for_session(CLI_SESSION + 1, &doc);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let agent = Agent { provider: &provider, registry: &registry, tools: &tools };
    let mut out = rt.block_on(agent.run(&mut draft, &mut ids, &prompt, &cfg, &mut |e| {
        match e {
            RunEvent::Text(t) => print!("{t}"),
            RunEvent::Thinking => {}
            // Tool calls stream in before they run, so print one line per finished call.
            RunEvent::ToolStarted { .. } | RunEvent::Steered(_) => {}
            RunEvent::ToolFinished { name, ok, summary, .. } => {
                print!("\n  {} {name}  {summary}", if ok { "✓" } else { "✗" })
            }
        }
        let _ = std::io::stdout().flush();
    }));
    rt.block_on(out.acknowledge(&provider));
    println!("\n");
    match &out.stop {
        Stop::Finished => {}
        Stop::Interrupted => println!("(stopped by user)"),
        Stop::EndTurn => println!("(the AI ended without calling finish)"),
        Stop::Budget(why) => println!("(stopped: {why})"),
        Stop::Failed(why) => println!("(AI run failed: {why}. Staged changes follow.)"),
    }
    if let Some(s) = &out.summary {
        println!("Summary: {s}");
    }
    let c = draft.changes();
    println!(
        "Staged: {} created, {} updated, {} moved, {} deleted · {} turns · {} in / {} out tokens{}",
        c.created.len(),
        c.updated.len(),
        c.moved.len(),
        c.deleted.len(),
        out.turns,
        out.usage.input_tokens,
        out.usage.output_tokens,
        out.session_id.as_deref().map(|s| format!(" · session {s}")).unwrap_or_default()
    );
    for w in &out.warnings {
        println!("warning: {w}");
    }
    let images = cfg.images();
    if draft.is_empty() {
        let receipt = vangogh_ai::completion::decide_scoped(
            &out.stop,
            &out.steps,
            Some(&draft),
            None,
            Some(doc.version()),
            None,
            &images,
        );
        if receipt.state == vangogh_ai::completion::WorkState::Partial {
            bail!("The run ended with unfinished work.");
        }
        return Ok(());
    }
    if apply {
        let v = vangogh_ai::verify::verify(&doc, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let receipt = vangogh_ai::completion::decide_scoped(
            &out.stop,
            &out.steps,
            Some(&draft),
            Some(&v),
            Some(doc.version()),
            None,
            &images,
        );
        if !receipt.may_apply() {
            bail!(
                "The proposal is incomplete, unverified or has notes for a person. The design file was left unchanged."
            );
        }
        let label = out.summary.clone().unwrap_or_else(|| prompt.clone());
        draft.accept(&mut doc, vangogh_doc::Actor::Agent { run_id: cfg.run_id.clone() }, label)?;
        vangogh_io::save_with_images(&file, doc.document(), &carried)?;
        println!("Applied and saved {}", file.display());
    } else {
        println!("Not applied (re-run with --apply to accept).");
    }
    Ok(())
}

fn print_tree(doc: &Doc, id: NodeId, depth: usize) {
    let Some(n) = doc.get(id) else { return };
    let icon = match n.kind {
        NodeKind::Document => "◼",
        NodeKind::Page => "▤",
        NodeKind::Frame if doc.is_screen(id) => "▢",
        NodeKind::Frame => "#",
        NodeKind::Group => "◫",
        NodeKind::Rectangle => "□",
        NodeKind::Ellipse => "○",
        NodeKind::Text => "T",
        NodeKind::Line => "╱",
        NodeKind::Polygon => "△",
        NodeKind::Star => "☆",
        NodeKind::Vector => "✒",
        NodeKind::BooleanOp => "⧉",
        NodeKind::Section => "▣",
        NodeKind::Slice => "⌗",
        NodeKind::Definitions => "⚙",
        NodeKind::VariableCollection => "▦",
        NodeKind::Variable => "◇",
        NodeKind::Style => "⁘",
        NodeKind::Component => "❖",
        NodeKind::ComponentSet => "⬚",
        NodeKind::Instance => "◈",
    };
    let mut extra = String::new();
    if n.kind.is_scene() {
        extra = format!("  {}×{} @ {},{}", n.size.w, n.size.h, n.transform.e, n.transform.f);
        if let Some(s) = &n.screen {
            extra.push_str(&format!(
                "  [{:?}{}]",
                s.device,
                s.preset_id.as_deref().map(|p| format!(" · {p}")).unwrap_or_default()
            ));
        }
        if !n.visible {
            extra.push_str("  (hidden)");
        }
    }
    println!("{}{} {}  {}{}", "  ".repeat(depth), icon, n.name, id, extra);
    for c in doc.children(id) {
        print_tree(doc, *c, depth + 1);
    }
}

/// A saved report (`--out`), or the bare result list `--json` printed before reports existed.
fn read_report(text: &str) -> serde_json::Result<vangogh_ai::eval_report::Report> {
    serde_json::from_str(text).or_else(|e| {
        let results: Vec<vangogh_ai::evals::EvalResult> = serde_json::from_str(text).map_err(|_| e)?;
        let cases = vangogh_ai::eval_report::summarize(&results);
        let repeat = cases.iter().map(|c| c.runs).max().unwrap_or(1);
        Ok(vangogh_ai::eval_report::Report { provider: "?".into(), model: "?".into(), repeat, cases, results })
    })
}

struct EvalOptions {
    only: Option<String>,
    repeat: usize,
    out: Option<PathBuf>,
    baseline: Option<PathBuf>,
    json: bool,
    min_pass: f64,
}

fn eval(paths: Vec<PathBuf>, runtime: adapters::Options, o: EvalOptions) -> Result<()> {
    use vangogh_ai::Toolset;
    use vangogh_ai::eval_report::{Report, compare, summarize};
    use vangogh_ai::evals::{EvalCase, builtin_cases, run_case};
    let mut cases: Vec<EvalCase> = vec![];
    if paths.is_empty() {
        cases = builtin_cases();
    }
    for p in &paths {
        let files: Vec<PathBuf> = if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(p)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|f| f.extension().is_some_and(|x| x == "json"))
                .collect();
            v.sort();
            v
        } else {
            vec![p.clone()]
        };
        for f in files {
            let text = std::fs::read_to_string(&f)?;
            cases.push(serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", f.display()))?);
        }
    }
    if let Some(only) = &o.only {
        cases.retain(|c| c.name.contains(only.as_str()));
    }
    if cases.is_empty() {
        bail!("no eval cases to run");
    }
    if o.repeat == 0 {
        bail!("--repeat must be at least 1");
    }
    // Read the baseline first: a typo shouldn't cost a whole suite of model calls.
    let mut baseline: Option<Report> = match &o.baseline {
        Some(path) => {
            let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            Some(read_report(&text).with_context(|| format!("{} is not an eval report", path.display()))?)
        }
        None => None,
    };
    // Compare like with like: the baseline's cases this run selects.
    if let (Some(b), Some(only)) = (&mut baseline, &o.only) {
        b.cases.retain(|c| c.name.contains(only.as_str()));
    }
    let which = runtime.provider.clone();
    let (provider, model) = runtime.open()?;
    let registry = Registry::standard();
    let tools = Toolset::new(&registry);
    let skills: Vec<vangogh_ai::Skill> = vangogh_ai::skills::builtin_skills().into_iter().map(|(s, _)| s).collect();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let mut results = vec![];
    for round in 0..o.repeat {
        if !o.json && o.repeat > 1 {
            println!("— run {} of {} —", round + 1, o.repeat);
        }
        for case in &cases {
            if !o.json {
                print!("{:<24} ", case.name);
                let _ = std::io::Write::flush(&mut std::io::stdout());
            }
            let r = rt.block_on(run_case(&provider, &registry, &tools, &skills, case, &model));
            if !o.json {
                print_eval_result(&r);
            }
            results.push(r);
        }
    }
    let passed = results.iter().filter(|r| r.passed).count();
    let share = passed as f64 / results.len() as f64;
    let calls: usize = results.iter().map(|r| r.tool_calls).sum();
    let failed: usize = results.iter().map(|r| r.failed_calls).sum();
    let first_try = if calls == 0 { 1.0 } else { 1.0 - failed as f64 / calls as f64 };
    let report =
        Report { provider: which, model: model.clone(), repeat: o.repeat, cases: summarize(&results), results };
    let comparison = baseline.as_ref().map(|b| compare(&b.cases, &report.cases));
    if let Some(path) = &o.out {
        std::fs::write(path, serde_json::to_string_pretty(&report)?)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    if o.json {
        out(serde_json::to_string_pretty(&serde_json::json!({
            "provider": report.provider,
            "model": report.model,
            "passed": passed,
            "total": report.results.len(),
            "toolCalls": calls,
            "failedCalls": failed,
            "firstTrySuccess": first_try,
            "cases": report.cases,
            "results": report.results,
            "comparison": comparison,
        }))?)?;
    } else {
        if o.repeat > 1 {
            println!("\nper case ({} runs each):", o.repeat);
            for c in &report.cases {
                println!(
                    "  {:<24} {}/{} passed · {:.1} turns · {:.1} calls · {:.0}k prompt · {:.1} s",
                    c.name,
                    c.passed,
                    c.runs,
                    c.mean_turns,
                    c.mean_tool_calls,
                    c.mean_prompt_tokens / 1000.0,
                    c.mean_duration_ms / 1000.0
                );
            }
        }
        println!(
            "\n{passed}/{} runs passed ({:.0}%) · tool calls {}/{calls} worked first try ({:.0}%) · {} {}",
            report.results.len(),
            share * 100.0,
            calls - failed,
            first_try * 100.0,
            report.provider,
            report.model
        );
        if let (Some(c), Some(b)) = (&comparison, &baseline) {
            println!(
                "\nvs baseline ({} {}): pass rate {:.0}% → {:.0}% on {} shared cases",
                b.provider,
                b.model,
                c.base_pass_rate * 100.0,
                c.pass_rate * 100.0,
                c.cases.len()
            );
            for d in c.cases.iter().filter(|d| d.pass_delta().abs() > 1e-9) {
                println!(
                    "  {} {:<24} {:.0}% → {:.0}% ({:+.1} turns, {:+.1} calls, {:+.0}k prompt)",
                    if d.pass_delta() > 0.0 { "▲" } else { "▼" },
                    d.name,
                    d.base_pass_rate * 100.0,
                    d.pass_rate * 100.0,
                    d.turns,
                    d.tool_calls,
                    d.prompt_tokens / 1000.0
                );
            }
            if !c.only_base.is_empty() {
                println!("  only in the baseline: {}", c.only_base.join(", "));
            }
            if !c.only_new.is_empty() {
                println!("  new cases: {}", c.only_new.join(", "));
            }
        }
    }
    if share + 1e-9 < o.min_pass {
        bail!("pass rate {:.0}% is below {:.0}%", share * 100.0, o.min_pass * 100.0);
    }
    Ok(())
}

fn print_eval_result(r: &vangogh_ai::evals::EvalResult) {
    match &r.error {
        Some(e) => println!("ERROR  {e}"),
        None => {
            let ok = r.checks.iter().filter(|c| c.ok).count();
            println!(
                "{}  {ok}/{} checks · {} turns ({} requests) · tools {}/{} first try · {}k prompt ({}k first, {}k cached) / {} out tokens · first change {} · {:.1} s · {}",
                if r.passed { "PASS " } else { "FAIL " },
                r.checks.len(),
                r.turns,
                r.model_requests,
                r.tool_calls - r.failed_calls,
                r.tool_calls,
                r.prompt_tokens / 1000,
                r.first_prompt_tokens / 1000,
                r.cache_read_tokens / 1000,
                r.output_tokens,
                r.first_change_ms.map_or("-".to_string(), |ms| format!("{:.1} s", ms as f64 / 1000.0)),
                r.duration_ms as f64 / 1000.0,
                r.stop.as_deref().unwrap_or("-")
            );
            for c in r.checks.iter().filter(|c| !c.ok) {
                println!("{:26}✗ {}", "", c.detail);
            }
            for e in &r.tool_errors {
                println!("{:26}↻ {e}", "");
            }
        }
    }
}
