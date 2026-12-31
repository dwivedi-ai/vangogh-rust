//! Validation: names, uniqueness, modes, types, values, code syntax and alias cycles.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::model::{Collection, Kind, Literal, Platform, TokenSet, Value, Variable};
use crate::names::{is_identifier, member_syntax, web_syntax};
use crate::{Error, Resolver};

impl TokenSet {
    /// Every problem in the set, or `Ok`. Import runs this; exporters run it first.
    pub fn validate(&self) -> Result<(), Vec<Error>> {
        let mut errs = Vec::new();
        let r = self.resolver();
        let mut collection_ids = HashSet::new();
        let mut ids = HashSet::new();
        for c in &self.collections {
            // Names are unique per collection (Figma's rule); platform names tell collections
            // apart where two share one (`names::platform_view`).
            let mut names = HashSet::new();
            if !collection_ids.insert(c.id.as_str()) {
                errs.push(Error::Duplicate { what: "collection id", value: c.id.clone() });
            }
            check_modes(c, &mut errs);
            for v in &c.variables {
                if !ids.insert(v.id.as_str()) {
                    errs.push(Error::Duplicate { what: "variable id", value: v.id.clone() });
                }
                if !names.insert(v.name.as_str()) {
                    errs.push(Error::Duplicate { what: "variable name", value: v.name.clone() });
                }
                if let Err(reason) = check_name(&v.name) {
                    errs.push(Error::InvalidName { name: v.name.clone(), reason });
                }
                check_variable(&r, c, v, &mut errs);
            }
        }
        errs.extend(cycles(self, &r));
        if errs.is_empty() { Ok(()) } else { Err(errs) }
    }
}

/// `Ok` when `name` is a valid token name: `/`-separated segments, each non-empty, without `.`,
/// `{` or `}`, not starting with `$`.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("it is empty".into());
    }
    for seg in name.split('/') {
        if seg.is_empty() {
            return Err("it has an empty group (a leading, trailing or doubled '/')".into());
        }
        if let Some(c) = seg.chars().find(|c| matches!(c, '.' | '{' | '}')) {
            return Err(format!("{seg:?} contains '{c}'"));
        }
        if seg.starts_with('$') {
            return Err(format!("{seg:?} starts with '$'"));
        }
    }
    Ok(())
}

fn check_modes(c: &Collection, errs: &mut Vec<Error>) {
    let err = |message: String| Error::Collection { collection: c.name.clone(), message };
    if c.modes.is_empty() {
        errs.push(err("has no modes".into()));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for m in &c.modes {
        if !ids.insert(m.id.as_str()) {
            errs.push(err(format!("duplicate mode id {:?}", m.id)));
        }
        if !names.insert(m.name.as_str()) {
            errs.push(err(format!("duplicate mode name {:?}", m.name)));
        }
        if m.name.is_empty() {
            errs.push(err("a mode has an empty name".into()));
        }
    }
    if !c.modes.is_empty() && c.mode(&c.default_mode).is_none() {
        errs.push(err(format!("default mode {:?} is not one of its modes", c.default_mode)));
    }
}

fn check_variable(r: &Resolver, c: &Collection, v: &Variable, errs: &mut Vec<Error>) {
    for m in &c.modes {
        match v.values_by_mode.get(&m.id) {
            None => errs.push(Error::MissingMode { variable: v.name.clone(), mode: m.name.clone() }),
            Some(value) => check_value(r, value, v.kind, &at(c, v, &m.name), errs),
        }
    }
    for id in v.values_by_mode.keys() {
        if c.mode(id).is_none() {
            errs.push(Error::UnknownMode { variable: v.name.clone(), mode: id.clone() });
        }
    }
    for (&p, s) in &v.code_syntax {
        let reason = match p {
            Platform::Web if web_syntax(s).is_none() => Some("expected a custom property like --color-bg"),
            Platform::Ios | Platform::Android if !is_identifier(member_syntax(s)) => {
                Some("its last '.' segment must be an identifier")
            }
            _ => None,
        };
        if let Some(reason) = reason {
            errs.push(Error::CodeSyntax {
                variable: v.name.clone(),
                platform: p.as_str(),
                value: s.clone(),
                reason: reason.into(),
            });
        }
    }
}

/// `color/bg (Dark)`; the mode is left out for single-mode collections.
pub(crate) fn at(c: &Collection, v: &Variable, mode_name: &str) -> String {
    if c.modes.len() > 1 { format!("{} ({mode_name})", v.name) } else { v.name.clone() }
}

fn check_value(r: &Resolver, value: &Value, expected: Kind, at: &str, errs: &mut Vec<Error>) {
    match value {
        Value::Alias(target) => match r.get(target) {
            None => errs.push(Error::UnknownAlias { at: at.into(), target: target.clone() }),
            Some((_, t)) if t.kind != expected => errs.push(Error::TypeMismatch {
                at: at.into(),
                expected: expected.to_string(),
                found: format!("an alias of {} ({})", t.name, t.kind),
            }),
            Some(_) => {}
        },
        Value::Literal(lit) if lit.kind() != expected => errs.push(Error::TypeMismatch {
            at: at.into(),
            expected: expected.to_string(),
            found: lit.kind().to_string(),
        }),
        Value::Literal(lit) => check_literal(r, lit, at, errs),
    }
}

fn check_literal(r: &Resolver, lit: &Literal, at: &str, errs: &mut Vec<Error>) {
    let mut bad = |message: String| errs.push(Error::InvalidValue { at: at.into(), message });
    let finite = |v: f64| v.is_finite();
    match lit {
        Literal::Color(c) => {
            for (ch, v) in [("r", c.r), ("g", c.g), ("b", c.b), ("a", c.a)] {
                if !(v.is_finite() && (0.0..=1.0).contains(&v)) {
                    bad(format!("color channel {ch} = {v} is outside 0–1"));
                }
            }
        }
        Literal::Dimension(d) if !finite(d.value) => bad(format!("dimension {} is not finite", d.value)),
        Literal::Number(n) if !finite(*n) => bad(format!("number {n} is not finite")),
        Literal::Duration(d) if !finite(d.value) => bad(format!("duration {} is not finite", d.value)),
        Literal::FontWeight(w) if !(1.0..=1000.0).contains(w) => bad(format!("font weight {w} is outside 1–1000")),
        Literal::FontFamily(f) if f.is_empty() => bad("font family list is empty".into()),
        Literal::FontFamily(f) if f.iter().any(|s| s.is_empty()) => bad("font family name is empty".into()),
        Literal::Shadow(list) if list.is_empty() => bad("shadow list is empty".into()),
        Literal::Shadow(list) => {
            for (i, s) in list.iter().enumerate() {
                for (field, value, kind) in s.fields() {
                    let at = if list.len() > 1 { format!("{at} [{i}].{field}") } else { format!("{at} {field}") };
                    check_value(r, value, kind, &at, errs);
                }
            }
        }
        Literal::Typography(t) => {
            for (field, value, kind) in t.fields() {
                check_value(r, value, kind, &format!("{at} {field}"), errs);
            }
        }
        _ => {}
    }
}

/// Alias targets in a value: the value itself, or the fields of a composite.
pub(crate) fn alias_targets(value: &Value) -> Vec<&str> {
    match value {
        Value::Alias(t) => vec![t.as_str()],
        Value::Literal(Literal::Shadow(list)) => {
            list.iter().flat_map(|s| s.fields()).filter_map(|(_, v, _)| alias_target(v)).collect()
        }
        Value::Literal(Literal::Typography(t)) => {
            t.fields().into_iter().filter_map(|(_, v, _)| alias_target(v)).collect()
        }
        Value::Literal(_) => Vec::new(),
    }
}

fn alias_target(v: &Value) -> Option<&str> {
    match v {
        Value::Alias(t) => Some(t),
        Value::Literal(_) => None,
    }
}

/// Alias cycles over (variable, mode) nodes. An alias to a variable of the same collection keeps
/// the mode; an alias into another collection may land in any of its modes (it is resolved in the
/// target collection's own active mode). So a cycle here is a loop under some mode combination.
fn cycles(set: &TokenSet, r: &Resolver) -> Vec<Error> {
    type Node = (usize, usize, usize); // collection, variable, mode index
    struct Walk<'a> {
        set: &'a TokenSet,
        r: &'a Resolver<'a>,
        state: HashMap<Node, bool>, // true = on the stack, false = done
        stack: Vec<Node>,
        seen: BTreeSet<Vec<String>>,
        errs: Vec<Error>,
    }
    impl Walk<'_> {
        fn edges(&self, (ci, vi, mi): Node) -> Vec<Node> {
            let c = &self.set.collections[ci];
            let Some(value) = c.variables[vi].values_by_mode.get(&c.modes[mi].id) else { return Vec::new() };
            let mut out = Vec::new();
            for t in alias_targets(value) {
                let Some(&(tc, tv)) = self.r.by_id.get(t) else { continue };
                if tc == ci {
                    out.push((tc, tv, mi));
                } else {
                    out.extend((0..self.set.collections[tc].modes.len()).map(|m| (tc, tv, m)));
                }
            }
            out
        }

        fn label(&self, (ci, vi, mi): Node) -> String {
            let c = &self.set.collections[ci];
            at(c, &c.variables[vi], &c.modes[mi].name)
        }

        fn visit(&mut self, node: Node) {
            self.state.insert(node, true);
            self.stack.push(node);
            for next in self.edges(node) {
                match self.state.get(&next) {
                    Some(true) => {
                        let start = self.stack.iter().position(|&n| n == next).expect("on the stack");
                        let path: Vec<Node> = self.stack[start..].to_vec();
                        let key: BTreeSet<String> =
                            path.iter().map(|&(c, v, _)| self.set.collections[c].variables[v].name.clone()).collect();
                        if self.seen.insert(key.into_iter().collect()) {
                            let mut cycle: Vec<String> = path.iter().map(|&n| self.label(n)).collect();
                            cycle.push(self.label(next));
                            self.errs.push(Error::AliasCycle { cycle });
                        }
                    }
                    Some(false) => {}
                    None => self.visit(next),
                }
            }
            self.stack.pop();
            self.state.insert(node, false);
        }
    }

    let mut walk = Walk { set, r, state: HashMap::new(), stack: Vec::new(), seen: BTreeSet::new(), errs: Vec::new() };
    for (ci, c) in set.collections.iter().enumerate() {
        for vi in 0..c.variables.len() {
            for mi in 0..c.modes.len() {
                if !walk.state.contains_key(&(ci, vi, mi)) {
                    walk.visit((ci, vi, mi));
                }
            }
        }
    }
    walk.errs
}
