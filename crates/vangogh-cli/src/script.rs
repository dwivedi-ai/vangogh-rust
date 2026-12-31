//! `.vangogh-script` files: a design file built through commands (`vangogh script`), the way a person
//! or the AI would build it — every change a registered command, so what a script makes is
//! exactly what the editor and the AI can make.
//!
//! ```text
//! # A comment.
//! @fonts "fonts"                         register the fonts listed in fonts/fonts.json
//! @library "reference-ds.vangogh"           enable a file as a library and copy all it publishes in
//! $page = page.create {}                 run a command; $page names what it selected
//! $items = $1(#${page} Frame[name="Items"])   name what a selector finds
//! node.rename {"id": $page, "name": "Components"}
//! $set = markup.apply {"parent": $page, "markup": <<<}
//! <Frame name="Kind=primary" …/>
//! >>>
//! each $l in $(ComponentSet[name="Button"] > Component > Text[name="Label"])
//!     component.bindProperty {"layer": $l, "field": "characters", "key": "Label"}
//! ```
//!
//! Arguments are JSON, over as many lines as their brackets need. Outside JSON strings:
//! - `$x` is the one id `$x` selected (an error when it selected none or several), `$x[*]` all of
//!   them (an array), `$x[2]` the third;
//! - `$(selector)` is every layer matching a selector (`vangogh_doc::Selector`), in document order,
//!   then every definition (`*[kind=variable][name^="light/"]`);
//!   `$1(selector)` the one layer that matches (an error otherwise); inside a selector `${x}` is
//!   `$x`'s id (`$1(#${card} Frame[name="Items"])`, a slot inside an instance);
//! - `$mode(Collection/Mode)` is the id of a variable collection's mode, by names (for
//!   `node.setMode`);
//! - `<<<` is the text block that follows the statement, up to a line `>>>` (several blocks
//!   follow in order); inside a block `${x}` is `$x`'s id;
//! - `@file("path")` is a file's text (paths are relative to the script).
//!
//! `each $v in <ids> <command> <args>` runs the command once per id, in order (the
//! statement may continue on the next lines).

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen, Selector};
use vangogh_schema::{NodeId, ROOT_ID};

/// One font of a `fonts.json` manifest.
#[derive(serde::Deserialize)]
struct FontEntry {
    file: String,
    family: String,
    /// Also the fallback for this script's characters (a language tag, e.g. `hi`).
    #[serde(default)]
    fallback: Option<String>,
}

/// Register the fonts a directory's `fonts.json` lists (`[{file, family, fallback?}]`), so text
/// is measured and drawn with them whatever the machine has installed.
pub fn register_fonts(dir: &Path) -> Result<usize> {
    let manifest = dir.join("fonts.json");
    let text = std::fs::read_to_string(&manifest).with_context(|| manifest.display().to_string())?;
    let entries: Vec<FontEntry> = serde_json::from_str(&text).with_context(|| manifest.display().to_string())?;
    for e in &entries {
        let path = dir.join(&e.file);
        let data = std::fs::read(&path).with_context(|| path.display().to_string())?;
        vangogh_render::fonts::register(&e.family, &data, 0, e.fallback.as_deref())
            .map_err(|m| anyhow!("{}: {m}", path.display()))?;
    }
    Ok(entries.len())
}

/// What running a script made.
pub struct Outcome {
    pub doc: Doc,
    pub carried: vangogh_io::CarriedImages,
    /// Commands run (each its own transaction).
    pub commands: usize,
}

/// Run the script at `path` on a new document (one page, "Page 1").
pub fn run(path: &Path, session: u32) -> Result<Outcome> {
    let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let doc = Doc::new_with_page("Page 1");
    let ids = IdGen::for_session(session, &doc);
    let mut r = Runner {
        carried: Default::default(),
        doc,
        ids,
        reg: Registry::standard(),
        vars: HashMap::new(),
        dir,
        name: path.display().to_string(),
        commands: 0,
    };
    r.script(&text)?;
    r.carried.retain(|hash, _| r.doc.users_of(&vangogh_doc::Ref::Image(hash.clone())).next().is_some());
    Ok(Outcome { doc: r.doc, carried: r.carried, commands: r.commands })
}

struct Runner {
    carried: vangogh_io::CarriedImages,
    doc: Doc,
    ids: IdGen,
    reg: Registry,
    vars: HashMap<String, Vec<NodeId>>,
    dir: PathBuf,
    name: String,
    commands: usize,
}

/// A statement: its first line's number and its text (continuation lines joined), plus the
/// text blocks that follow it.
struct Stmt {
    line: usize,
    text: String,
    blocks: Vec<String>,
}

impl Runner {
    fn script(&mut self, text: &str) -> Result<()> {
        let lines: Vec<&str> = text.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i].trim();
            i += 1;
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let start = i;
            let mut stmt = Stmt { line: start, text: line.to_string(), blocks: vec![] };
            // Continuation: until the brackets balance (and an `each … in …` has its command).
            while !complete(&stmt.text) {
                ensure!(i < lines.len(), "{}:{start}: the statement isn't finished", self.name);
                stmt.text.push('\n');
                stmt.text.push_str(lines[i]);
                i += 1;
            }
            for _ in 0..count_blocks(&stmt.text) {
                let mut block = vec![];
                loop {
                    ensure!(i < lines.len(), "{}:{start}: a <<< block has no closing >>>", self.name);
                    let l = lines[i];
                    i += 1;
                    if l.trim_end() == ">>>" {
                        break;
                    }
                    block.push(l);
                }
                stmt.blocks.push(block.join("\n"));
            }
            self.statement(&stmt).with_context(|| format!("{}:{}", self.name, stmt.line))?;
        }
        Ok(())
    }

    fn statement(&mut self, s: &Stmt) -> Result<()> {
        let text = s.text.trim();
        if let Some(rest) = text.strip_prefix('@') {
            return self.directive(rest);
        }
        if let Some(rest) = text.strip_prefix("each ") {
            let rest = rest.trim_start();
            let (var, rest) = var_name(rest).context("each $name in <ids> <command> …")?;
            let rest = rest.trim_start().strip_prefix("in").context("each $name in <ids> <command> …")?.trim_start();
            let (list, rest) = self.ids_expr(rest)?;
            for id in list {
                self.vars.insert(var.clone(), vec![id]);
                self.exec(None, rest.trim_start(), &s.blocks)?;
            }
            self.vars.remove(&var);
            return Ok(());
        }
        // `$x = command …`, or `$x = $(selector)` (names what the selector finds).
        if let Some((var, rest)) = var_name(text)
            && let Some(rest) = rest.trim_start().strip_prefix('=')
        {
            let rest = rest.trim_start();
            if rest.starts_with("$(") || rest.starts_with("$1(") {
                let (ids, tail) = self.ids_expr(rest)?;
                ensure!(tail.trim().is_empty(), "${var} = $(selector) takes nothing after the selector");
                self.vars.insert(var, ids);
                return Ok(());
            }
            return self.exec(Some(var), rest, &s.blocks);
        }
        self.exec(None, text, &s.blocks)
    }

    fn directive(&mut self, text: &str) -> Result<()> {
        let (name, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let path = || -> Result<PathBuf> {
            let p: String = serde_json::from_str(arg.trim()).context("the directive takes a quoted path")?;
            Ok(self.dir.join(p))
        };
        match name {
            "fonts" => {
                register_fonts(&path()?)?;
            }
            "library" => {
                // As the server publishes and inserts (5.9): the file's items and what they use,
                // copied in tagged {fileKey = the file's name, version 1}; the library enabled.
                let path = path()?;
                let (lib, images) = vangogh_io::load_with_images(&path)?;
                self.carried.extend(images);
                let key = path.file_stem().and_then(|s| s.to_str()).context("a library file name")?.to_string();
                let (_, items) = vangogh_commands::library::snapshot(&lib).map_err(|e| anyhow!(e.message))?;
                let keys: Vec<NodeId> = items.iter().filter_map(|i| i.key.parse().ok()).collect();
                let definitions = lib.definitions_of(&keys);
                self.run_command("library.enable", serde_json::json!({ "file": key, "name": key }))?;
                self.run_command(
                    "library.import",
                    serde_json::json!({ "file": key, "version": "1", "definitions": definitions }),
                )?;
            }
            other => bail!("unknown directive @{other} (@fonts, @library)"),
        }
        Ok(())
    }

    /// `$x[*]`, `$x`, `$(selector)` at the start of `s`: the ids, and the rest of `s`.
    fn ids_expr<'a>(&self, s: &'a str) -> Result<(Vec<NodeId>, &'a str)> {
        if s.starts_with("$(") || s.starts_with("$1(") {
            let open = s.find('(').unwrap();
            let end = closing_paren(s, open)?;
            let ids = self.select(&self.interpolate(&s[open + 1..end])?)?;
            let ids = if s.starts_with("$1(") { vec![one(ids, &s[..=end])?] } else { ids };
            return Ok((ids, &s[end + 1..]));
        }
        let (var, rest) = var_name(s).context("expected $name or $(selector)")?;
        let (index, rest) = index_suffix(rest)?;
        Ok((self.var(&var, index)?, rest))
    }

    fn select(&self, selector: &str) -> Result<Vec<NodeId>> {
        let sel = Selector::parse(selector.trim()).map_err(|e| anyhow!("$({selector}): {e}"))?;
        let mut ids = self.doc.select(&sel, ROOT_ID, usize::MAX);
        if let Some(defs) = self.doc.definitions() {
            ids.extend(self.doc.select(&sel, defs, usize::MAX));
        }
        Ok(ids)
    }

    /// The ids of `$var` (`index`: None = the one, Some(None) = all, Some(Some(n)) = the n-th).
    fn var(&self, var: &str, index: Option<Option<usize>>) -> Result<Vec<NodeId>> {
        let ids = self.vars.get(var).with_context(|| format!("${var} isn't set"))?;
        Ok(match index {
            None => vec![one(ids.clone(), &format!("${var}"))?],
            Some(None) => ids.clone(),
            Some(Some(n)) => vec![*ids.get(n).with_context(|| format!("${var} has {} ids", ids.len()))?],
        })
    }

    /// Run `command args` (the text after the command's name is its JSON arguments).
    fn exec(&mut self, bind: Option<String>, text: &str, blocks: &[String]) -> Result<()> {
        let (command, args) = text.split_once(char::is_whitespace).unwrap_or((text, "{}"));
        let args = self.expand(args.trim(), blocks)?;
        let args: Value = serde_json::from_str(&args).with_context(|| format!("{command}: arguments: {args}"))?;
        let select = self.run_command(command, args)?;
        if let Some(var) = bind {
            self.vars.insert(var, select);
        }
        Ok(())
    }

    fn run_command(&mut self, command: &str, args: Value) -> Result<Vec<NodeId>> {
        let actor = Actor::User { id: "cli".into() };
        let (_, select) = self
            .reg
            .exec(&mut self.doc, &mut self.ids, actor, command, args)
            .map_err(|e| anyhow!("{command}: {}", e.message))?;
        self.commands += 1;
        Ok(select.unwrap_or_default())
    }

    /// The arguments' JSON with `$…`, `<<<` and `@file(…)` replaced (outside JSON strings).
    fn expand(&self, args: &str, blocks: &[String]) -> Result<String> {
        let mut out = String::with_capacity(args.len());
        let mut blocks = blocks.iter();
        let mut rest = args;
        while let Some(c) = rest.chars().next() {
            if c == '"' {
                let end = string_end(rest)?;
                out.push_str(&rest[..end]);
                rest = &rest[end..];
            } else if let Some(r) = rest.strip_prefix("<<<") {
                let block = blocks.next().context("more <<< than text blocks")?;
                out.push_str(&serde_json::to_string(&self.interpolate(block)?)?);
                rest = r;
            } else if let Some(r) = rest.strip_prefix("@file(") {
                let end = r.find(')').context("@file(\"path\")")?;
                let p: String = serde_json::from_str(r[..end].trim()).context("@file(\"path\")")?;
                let path = self.dir.join(p);
                let text = std::fs::read_to_string(&path).with_context(|| path.display().to_string())?;
                out.push_str(&serde_json::to_string(&text)?);
                rest = &r[end + 1..];
            } else if let Some(r) = rest.strip_prefix("$mode(") {
                let end = r.find(')').context("$mode(Collection/Mode)")?;
                out.push_str(&serde_json::to_string(&self.mode(r[..end].trim())?.to_string())?);
                rest = &r[end + 1..];
            } else if c == '$' {
                let (ids, r) = self.ids_expr(rest)?;
                let consumed = &rest[..rest.len() - r.len()];
                let strs: Vec<String> = ids.iter().map(NodeId::to_string).collect();
                if consumed.starts_with("$(") || consumed.ends_with("[*]") {
                    out.push_str(&serde_json::to_string(&strs)?);
                } else {
                    out.push_str(&serde_json::to_string(&strs[0])?);
                }
                rest = r;
            } else {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        Ok(out)
    }

    /// The mode `Collection/Mode` names (a collection's name may itself hold `/`: the last part
    /// is the mode).
    fn mode(&self, path: &str) -> Result<vangogh_schema::ModeId> {
        let (collection, mode) = path.rsplit_once('/').context("$mode(Collection/Mode)")?;
        let defs = self.doc.definitions().context("the file has no variable collections")?;
        let found: Vec<_> = self
            .doc
            .subtree(defs)
            .into_iter()
            .filter_map(|id| self.doc.get(id))
            .filter(|n| n.name == collection)
            .filter_map(|n| n.variable_collection.as_deref())
            .flat_map(|c| c.modes.iter().filter(|m| m.name == mode).map(|m| m.mode_id))
            .collect();
        one(found, &format!("$mode({path})"))
    }

    /// A text block with `${x}` / `${x[2]}` replaced by ids.
    fn interpolate(&self, block: &str) -> Result<String> {
        let mut out = String::with_capacity(block.len());
        let mut rest = block;
        while let Some(at) = rest.find("${") {
            out.push_str(&rest[..at]);
            let end = rest[at..].find('}').context("${name} isn't closed")? + at;
            let inner = &rest[at + 2..end];
            let (var, tail) = var_name(&format!("${inner}")).map(|(v, t)| (v, t.to_string())).context("${name}")?;
            let (index, tail) = index_suffix(&tail)?;
            ensure!(tail.is_empty(), "${{{inner}}}: one id ($x or $x[n])");
            ensure!(index != Some(None), "${{{inner}}}: one id ($x or $x[n])");
            out.push_str(&self.var(&var, index)?[0].to_string());
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }
}

/// The single id of a selection, or an error naming `what`.
fn one(ids: Vec<NodeId>, what: &str) -> Result<NodeId> {
    match ids[..] {
        [id] => Ok(id),
        _ => bail!("{what} is {} ids, not one", ids.len()),
    }
}

/// `$name` at the start of `s` (letters, digits, `_`, `-`): the name and the rest.
fn var_name(s: &str) -> Option<(String, &str)> {
    let s = s.strip_prefix('$')?;
    let end = s.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).unwrap_or(s.len());
    (end > 0).then(|| (s[..end].to_string(), &s[end..]))
}

/// `[*]` → Some(None), `[n]` → Some(Some(n)), nothing → None; and the rest.
fn index_suffix(s: &str) -> Result<(Option<Option<usize>>, &str)> {
    let Some(r) = s.strip_prefix('[') else { return Ok((None, s)) };
    let end = r.find(']').context("[ isn't closed")?;
    let inner = r[..end].trim();
    let index = if inner == "*" { None } else { Some(inner.parse().with_context(|| format!("[{inner}]"))?) };
    Ok((Some(index), &r[end + 1..]))
}

/// The byte just past the JSON string starting at `s[0] == '"'`.
fn string_end(s: &str) -> Result<usize> {
    let mut escaped = false;
    for (i, c) in s.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Ok(i + 1),
            _ => {}
        }
    }
    bail!("a string isn't closed")
}

/// The `)` matching the `(` at `open` (quotes and nested parentheses skipped).
fn closing_paren(s: &str, open: usize) -> Result<usize> {
    let (mut depth, mut quote) = (0, None::<char>);
    for (i, c) in s[open..].char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => {
                depth -= 1;
                if depth == 0 {
                    return Ok(open + i);
                }
            }
            _ => {}
        }
    }
    bail!("$( isn't closed")
}

/// Brackets outside strings and `$( … )` balance, and the statement has its arguments.
fn complete(text: &str) -> bool {
    let (mut depth, mut in_str, mut escaped) = (0i32, false, false);
    for c in text.chars() {
        if in_str {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth -= 1,
            _ => {}
        }
    }
    // A statement ends with its arguments: `{…}` closed (a directive or a bare command needs
    // none).
    let each_without_args = text.trim_start().starts_with("each ") && !text.contains('{');
    depth <= 0 && !text.trim_end().ends_with(" in") && !each_without_args
}

/// How many `<<<` the statement has outside strings.
fn count_blocks(text: &str) -> usize {
    let (mut n, mut in_str, mut escaped) = (0, false, false);
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if in_str {
            match c {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_str = false,
                _ => {}
            }
        } else if c == b'"' {
            in_str = true;
        } else if text[i..].starts_with("<<<") {
            n += 1;
            i += 3;
            continue;
        }
        i += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_text(text: &str) -> Result<Outcome> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("t.vangogh-script");
        std::fs::write(&path, text)?;
        run(&path, 9)
    }

    #[test]
    fn variables_blocks_selectors_and_each() {
        let out = run_text(
            r##"
# A page, a frame from markup, then every text in it renamed.
$page = page.create {}
node.rename {"id": $page, "name": "Two"}
$made = markup.apply {"parent": $page, "markup": <<<}
<Frame name="Card" w=200 h=100><Text name="A">a</Text><Text name="B">b</Text></Frame>
>>>
each $t in $(Frame[name="Card"] > Text)
    node.rename {"id": $t, "name": "Renamed"}
node.renameMany {"renames": [
    {"id": $made, "name": "Box"}
]}
$again = markup.apply {"markup": <<<, "parent": $page}
<Frame id="${made}" fill="#FF0000"/>
>>>
"##,
        )
        .unwrap();
        let doc = out.doc;
        let page = doc.pages()[1];
        assert_eq!(doc.get(page).unwrap().name, "Two");
        let card = doc.children(page)[0];
        assert_eq!(doc.get(card).unwrap().name, "Box");
        let names: Vec<&str> = doc.children(card).iter().map(|c| doc.get(*c).unwrap().name.as_str()).collect();
        assert_eq!(names, ["Renamed", "Renamed"]);
        assert_eq!(out.commands, 7);
    }

    #[test]
    fn selections_selectors_with_ids_and_modes() {
        let out = run_text(
            r##"
$card = markup.apply {"markup": <<<}
<Frame name="Card" w=200 h=100><Frame name="Items" w=200 h=50/></Frame>
<Frame name="Other" w=10 h=10><Frame name="Items" w=10 h=10/></Frame>
>>>
$items = $1(#${card[0]} > Frame[name="Items"])
markup.apply {"markup": <<<}
<Frame id="${items}"><Text name="A">a</Text></Frame>
>>>
$col = variable.createCollection {"name": "Theme", "modes": ["Light", "Dark"]}
node.setMode {"ids": [$card[0]], "collection": $col, "mode": $mode(Theme/Dark)}
"##,
        )
        .unwrap();
        let doc = out.doc;
        let card = doc.children(doc.pages()[0])[0];
        let items = doc.children(card)[0];
        assert_eq!(doc.get(doc.children(items)[0]).unwrap().name, "A");
        let col = doc.get(card).unwrap().explicit_variable_modes.clone().unwrap();
        let (c, m) = col.into_iter().next().unwrap();
        let modes = &doc.get(c).unwrap().variable_collection.as_ref().unwrap().modes;
        assert_eq!(modes.iter().find(|x| x.mode_id == m).unwrap().name, "Dark");
        let e = run_text("$c = variable.createCollection {\"name\": \"T\"}\nnode.setMode {\"ids\": [], \"collection\": $c, \"mode\": $mode(T/Nope)}\n").err().unwrap();
        assert!(format!("{e:#}").contains("$mode(T/Nope) is 0 ids"), "{e:#}");
    }

    #[test]
    fn errors_name_the_line() {
        let e = run_text("page.create {}\n\nnode.rename {\"id\": $nope, \"name\": \"x\"}\n").err().unwrap();
        let msg = format!("{e:#}");
        assert!(msg.contains("t.vangogh-script:3") && msg.contains("$nope isn't set"), "{msg}");
        let e = run_text("$p = page.create {}\n$q = $1(Page)\n").err().unwrap();
        assert!(format!("{e:#}").contains(":2") && format!("{e:#}").contains("is 2 ids, not one"), "{e:#}");
        let e = run_text("$p = page.create {}\nnode.rename {\"id\": $1(Page), \"name\": \"x\"}\n").err().unwrap();
        assert!(format!("{e:#}").contains("is 2 ids, not one"), "{e:#}");
    }
}
