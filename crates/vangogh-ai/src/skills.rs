//! Skills (docs/16 § Skills): reusable AI capabilities written as `SKILL.md` — a small
//! frontmatter (name, description, max write scope, default mode, allowed tools) followed by the
//! instructions in Markdown. Built-in skills ship with vanGogh; users and projects add their own
//! (`~/.vangogh/skills/<name>/SKILL.md`, `<project>/.vangogh/skills/<name>/SKILL.md`).

use crate::tools::{Toolset, tool_name};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The largest part of the file a skill may change. The run's write scope is derived from the
/// selection and capped by this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SkillScope {
    /// Only the selected layers.
    Selection,
    /// The screens that contain the selection.
    Screen,
    /// The page of the selection (it may add layers next to it, e.g. variants).
    Page,
    /// The whole file.
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SkillMode {
    Suggest,
    Apply,
}

/// When a skill joins a run (frontmatter `load:`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SkillLoad {
    /// Only when invoked (`/name`).
    #[default]
    Manual,
    /// Loaded by the server into every design run ([`is_design_run`]): guidance, not a task.
    Design,
    /// Loaded into every run.
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SkillSource {
    Builtin,
    User,
    Project,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub scope: SkillScope,
    pub mode: SkillMode,
    /// Commands the skill may use (e.g. `node.rename`); `None` = all of them. Reads and `finish`
    /// are always allowed.
    pub tools: Option<Vec<String>>,
    /// The Markdown after the frontmatter: what the model is told to do.
    pub instructions: String,
    pub source: SkillSource,
    pub load: SkillLoad,
}

/// Something wrong with a `SKILL.md`, for people editing it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkillProblem {
    /// 1-based line in the file, when it points at one.
    pub line: Option<usize>,
    pub message: String,
}

impl SkillProblem {
    fn at(line: usize, message: impl Into<String>) -> Self {
        SkillProblem { line: Some(line), message: message.into() }
    }
    fn general(message: impl Into<String>) -> Self {
        SkillProblem { line: None, message: message.into() }
    }
}

/// Skill names: lowercase words joined by `-` (they're typed after `/` in the composer).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.split('-').all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

const MAX_SKILL_BYTES: usize = 64 * 1024;

/// Parse a `SKILL.md`. `tools` (when given) checks that listed commands exist.
pub fn parse_skill(text: &str, source: SkillSource, tools: Option<&Toolset>) -> Result<Skill, Vec<SkillProblem>> {
    let mut problems = vec![];
    if text.len() > MAX_SKILL_BYTES {
        return Err(vec![SkillProblem::general("SKILL.md is larger than 64 KB")]);
    }
    let lines: Vec<&str> = text.lines().collect();
    if lines.first().map(|l| l.trim()) != Some("---") {
        return Err(vec![SkillProblem::at(
            1,
            "start with a frontmatter block: a line with ---, the settings, then ---",
        )]);
    }
    let Some(end) = lines.iter().skip(1).position(|l| l.trim() == "---").map(|i| i + 1) else {
        return Err(vec![SkillProblem::at(1, "the frontmatter has no closing --- line")]);
    };
    let (mut name, mut description, mut scope, mut mode, mut allowed) = (None, None, None, None, None);
    let mut load = (SkillLoad::Manual, 0);
    for (i, raw) in lines.iter().enumerate().take(end).skip(1) {
        let line_no = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            problems.push(SkillProblem::at(line_no, format!("expected `key: value`, found {line:?}")));
            continue;
        };
        let key = key.trim();
        // Allow trailing `# comments` on values.
        let value = value.split(" #").next().unwrap_or("").trim().trim_matches('"').trim_matches('\'');
        match key {
            "name" => name = Some((value.to_string(), line_no)),
            "description" => description = Some(value.to_string()),
            "scope" => match value {
                "selection" => scope = Some(SkillScope::Selection),
                "screen" => scope = Some(SkillScope::Screen),
                "page" => scope = Some(SkillScope::Page),
                "file" => scope = Some(SkillScope::File),
                other => problems.push(SkillProblem::at(
                    line_no,
                    format!("scope must be selection, screen, page or file (found {other:?})"),
                )),
            },
            "mode" => match value {
                "suggest" => mode = Some(SkillMode::Suggest),
                "apply" => mode = Some(SkillMode::Apply),
                other => {
                    problems.push(SkillProblem::at(line_no, format!("mode must be suggest or apply (found {other:?})")))
                }
            },
            "tools" => {
                let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
                    problems
                        .push(SkillProblem::at(line_no, "tools must be a list like [node.rename, text.setContent]"));
                    continue;
                };
                let list: Vec<String> = inner
                    .split(',')
                    .map(|t| t.trim().trim_matches('"').to_string())
                    .filter(|t| !t.is_empty())
                    .collect();
                if let Some(ts) = tools {
                    for t in &list {
                        if ts.target(&tool_name(t)).is_none() {
                            problems.push(SkillProblem::at(
                                line_no,
                                format!("unknown tool {t:?} (use command names like node.setFill)"),
                            ));
                        }
                    }
                }
                allowed = Some(list);
            }
            "load" => match value {
                "manual" => load = (SkillLoad::Manual, line_no),
                "design" => load = (SkillLoad::Design, line_no),
                "always" => load = (SkillLoad::Always, line_no),
                other => problems.push(SkillProblem::at(
                    line_no,
                    format!("load must be manual, design or always (found {other:?})"),
                )),
            },
            other => problems.push(SkillProblem::at(line_no, format!("unknown setting {other:?}"))),
        }
    }
    let name = match name {
        Some((n, line)) if !valid_name(&n) => {
            problems.push(SkillProblem::at(line, "name must be lowercase words joined by - (e.g. make-responsive)"));
            n
        }
        Some((n, _)) => n,
        None => {
            problems.push(SkillProblem::general("missing `name:`"));
            String::new()
        }
    };
    let description = description.filter(|d| !d.is_empty()).unwrap_or_else(|| {
        problems.push(SkillProblem::general("missing `description:` (one sentence: what the skill does)"));
        String::new()
    });
    // A loaded skill is guidance for runs that have their own task, scope and tools.
    if load.0 != SkillLoad::Manual && (scope.is_some() || allowed.is_some()) {
        problems.push(SkillProblem::at(
            load.1,
            "a skill with load: design or always is guidance for other runs: remove its scope and tools",
        ));
    }
    let instructions = lines[end + 1..].join("\n").trim().to_string();
    if instructions.is_empty() {
        problems.push(SkillProblem::general(
            "add instructions after the frontmatter (what the AI should do, step by step)",
        ));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Skill {
        name,
        description,
        scope: scope.unwrap_or(SkillScope::Selection),
        mode: mode.unwrap_or(SkillMode::Suggest),
        tools: allowed,
        instructions,
        source,
        load: load.0,
    })
}

const BUILTIN: &[&str] = &[
    include_str!("../skills/design-sense/SKILL.md"),
    include_str!("../skills/research-project/SKILL.md"),
    include_str!("../skills/fix-issues/SKILL.md"),
    include_str!("../skills/explain/SKILL.md"),
    include_str!("../skills/rename-layers/SKILL.md"),
    include_str!("../skills/match-style/SKILL.md"),
    include_str!("../skills/generate-states/SKILL.md"),
    include_str!("../skills/make-responsive/SKILL.md"),
    include_str!("../skills/adapt-device/SKILL.md"),
    include_str!("../skills/write-content/SKILL.md"),
    include_str!("../skills/review-screen/SKILL.md"),
    include_str!("../skills/polish-hierarchy/SKILL.md"),
    include_str!("../skills/icon-variants/SKILL.md"),
    include_str!("../skills/convert-to-auto-layout/SKILL.md"),
    include_str!("../skills/fix-spacing/SKILL.md"),
    include_str!("../skills/insert-instance/SKILL.md"),
    include_str!("../skills/bind-tokens/SKILL.md"),
    include_str!("../skills/make-variants-states/SKILL.md"),
    include_str!("../skills/extract-component/SKILL.md"),
    include_str!("../skills/on-system-screen/SKILL.md"),
];

/// The skills that ship with vanGogh, with their source text.
pub fn builtin_skills() -> Vec<(Skill, &'static str)> {
    BUILTIN
        .iter()
        .map(|text| (parse_skill(text, SkillSource::Builtin, None).expect("built-in skills are valid"), *text))
        .collect()
}

/// Commands that change only names, not how the design looks.
const NAMING_COMMANDS: &[&str] = &["node.rename"];

/// Whether a run may create or restyle layers, so the `load: design` skills join it: every run
/// without a skill (free and quick prompts, Visual edits ✨, `@ai` threads), and every skill run
/// whose tool list — none means every command — holds a command that changes more than names.
/// `explain` (`tools: []`) and `rename-layers` (`[node.rename]`) are not design runs.
pub fn is_design_run(invoked: Option<&Skill>) -> bool {
    match invoked.and_then(|s| s.tools.as_ref()) {
        None => true,
        Some(list) => list.iter().any(|t| !NAMING_COMMANDS.contains(&t.as_str())),
    }
}

/// The skills from `available` that join a run of `invoked` (None: a free prompt) by themselves:
/// `load: always` ones, and `load: design` ones on [design runs](is_design_run).
pub fn autoload(available: &[Skill], invoked: Option<&Skill>) -> Vec<Skill> {
    let design = is_design_run(invoked);
    available
        .iter()
        .filter(|s| invoked.is_none_or(|i| i.name != s.name))
        .filter(|s| match s.load {
            SkillLoad::Manual => false,
            SkillLoad::Design => design,
            SkillLoad::Always => true,
        })
        .cloned()
        .collect()
}

/// Project settings for the rules of automatically loaded skills.
/// Only `off` controls guidance and lint. `kept` preserves historical summary excerpts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesignSenseConfig {
    pub off: Vec<RuleNote>,
    pub kept: Vec<RuleNote>,
}

/// A disabled rule and its reason, or a kept summary excerpt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleNote {
    pub rule: String,
    pub note: String,
    /// When it was decided (YYYY-MM-DD).
    pub date: String,
}

impl DesignSenseConfig {
    pub fn is_off(&self, rule: &str) -> bool {
        self.off.iter().any(|r| r.rule == rule)
    }
}

/// The rule id a skill line declares: `- [read-measure] Long text …` → `read-measure`.
fn rule_id(line: &str) -> Option<&str> {
    let id = line.strip_prefix("- [")?.split_once(']')?.0;
    valid_name(id).then_some(id)
}

impl Skill {
    /// Filter explicit project settings without projecting historical notes into a prompt.
    pub fn loaded_block(&self, rules: &DesignSenseConfig) -> String {
        let mut text = String::new();
        let mut skipping = false;
        for line in self.instructions.lines() {
            if let Some(id) = rule_id(line) {
                skipping = rules.is_off(id);
            } else if !line.starts_with(char::is_whitespace) || line.trim().is_empty() {
                skipping = false; // a continuation line belongs to the rule above it
            }
            if !skipping {
                text.push_str(line);
                text.push('\n');
            }
        }
        format!("\n\n## Skill: {}\n{}", self.name, text.trim_end())
    }

    /// The block appended to the system prompt for a run of this skill.
    pub fn system_block(&self) -> String {
        format!("\n\n## Skill: {}\n{}\n\n{}", self.name, self.description, self.instructions)
    }

    /// The write scope of a run of this skill, from the selection and the skill's max scope
    /// (docs/16 § Safety: skills declare a max scope): the selection itself, the screens or pages
    /// it is on, or the whole file (empty). The server and `vangogh eval` both use it.
    pub fn write_scope(
        &self,
        doc: &vangogh_doc::Doc,
        selection: &[vangogh_schema::NodeId],
    ) -> Result<Vec<vangogh_schema::NodeId>, vangogh_commands::CommandError> {
        let need = || vangogh_commands::CommandError::invalid(format!("select the layers to run /{} on", self.name));
        let mut out = vec![];
        let mut push = |id| {
            if !out.contains(&id) {
                out.push(id);
            }
        };
        match self.scope {
            SkillScope::File => return Ok(vec![]),
            _ if selection.is_empty() => return Err(need()),
            SkillScope::Selection => selection.iter().for_each(|id| push(*id)),
            SkillScope::Screen => {
                for id in selection {
                    let screen =
                        std::iter::once(*id).chain(doc.ancestors(*id)).find(|a| doc.is_screen(*a)).unwrap_or(*id);
                    push(screen);
                }
            }
            SkillScope::Page => {
                for id in selection {
                    push(doc.page_of(*id).unwrap_or(*id));
                }
            }
        }
        Ok(out)
    }

    /// Whether a tool may be called in a run of this skill.
    pub fn allows_tool(&self, tool: &str) -> bool {
        match &self.tools {
            None => true,
            Some(list) => crate::tools::READ_TOOLS.contains(&tool) || list.iter().any(|t| tool_name(t) == tool),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_parse_and_reference_real_tools() {
        let ts = Toolset::new(&vangogh_commands::Registry::standard());
        let all = builtin_skills();
        assert!(all.len() >= 9);
        for (s, text) in &all {
            assert!(valid_name(&s.name), "{}", s.name);
            parse_skill(text, SkillSource::Builtin, Some(&ts)).unwrap_or_else(|p| panic!("{}: {p:?}", s.name));
        }
        let rename = all.iter().find(|(s, _)| s.name == "rename-layers").unwrap().0.clone();
        assert!(
            rename.allows_tool("node_rename")
                && rename.allows_tool("get_outline")
                && !rename.allows_tool("node_delete")
        );
        let explain = all.iter().find(|(s, _)| s.name == "explain").unwrap().0.clone();
        assert_eq!(explain.tools, Some(vec![]));
        assert!(!explain.allows_tool("node_setFill") && explain.allows_tool("finish"));
    }

    #[test]
    fn problems_point_at_lines() {
        let ts = Toolset::new(&vangogh_commands::Registry::standard());
        let text = "---\nname: Bad Name\nscope: galaxy\ntools: [node.fly]\ncolor: red\n---\n";
        let p = parse_skill(text, SkillSource::Project, Some(&ts)).unwrap_err();
        let lines: Vec<_> = p.iter().map(|x| x.line).collect();
        assert!(
            lines.contains(&Some(2))
                && lines.contains(&Some(3))
                && lines.contains(&Some(4))
                && lines.contains(&Some(5)),
            "{p:?}"
        );
        assert!(p.iter().any(|x| x.message.contains("description")));
        assert!(p.iter().any(|x| x.message.contains("instructions")));
        assert_eq!(parse_skill("no frontmatter", SkillSource::User, None).unwrap_err()[0].line, Some(1));
        assert!(parse_skill("---\nname: x\n", SkillSource::User, None).unwrap_err()[0].message.contains("closing"));
    }

    #[test]
    fn defaults_and_comments() {
        let s = parse_skill(
            "---\nname: tidy\ndescription: Tidy up. # short\n---\n## Steps\nDo it.",
            SkillSource::Project,
            None,
        )
        .unwrap();
        assert_eq!((s.scope, s.mode, s.tools.clone()), (SkillScope::Selection, SkillMode::Suggest, None));
        assert_eq!(s.description, "Tidy up.");
        assert!(s.system_block().contains("## Skill: tidy") && s.system_block().contains("Do it."));
        assert!(!valid_name("UP") && !valid_name("a--b") && valid_name("make-2-states"));
    }

    fn builtin(name: &str) -> Skill {
        builtin_skills().into_iter().find(|(s, _)| s.name == name).unwrap().0
    }

    #[test]
    fn design_sense_loads_on_every_run_that_can_change_how_the_design_looks() {
        let all: Vec<Skill> = builtin_skills().into_iter().map(|(s, _)| s).collect();
        let ds = builtin("design-sense");
        assert_eq!((ds.load, ds.tools.clone()), (SkillLoad::Design, None));
        // A free prompt (also quick prompts, Visual edits, @ai threads) is a design run.
        assert_eq!(autoload(&all, None).iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["design-sense"]);
        let mut design = vec![];
        for s in all.iter().filter(|s| s.load == SkillLoad::Manual) {
            let loaded = autoload(&all, Some(s));
            assert!(loaded.iter().all(|l| l.name == "design-sense"));
            if !loaded.is_empty() {
                design.push(s.name.as_str());
            }
        }
        design.sort();
        assert_eq!(
            design,
            [
                "adapt-device",
                "bind-tokens",
                "convert-to-auto-layout",
                "extract-component",
                "fix-issues",
                "fix-spacing",
                "generate-states",
                "icon-variants",
                "insert-instance",
                "make-responsive",
                "make-variants-states",
                "match-style",
                "on-system-screen",
                "polish-hierarchy",
                "review-screen",
                "write-content"
            ],
            "only explain (changes nothing) and rename-layers (names only) run without it"
        );
        // A loaded skill never loads into itself, and `always` loads everywhere.
        let always = Skill { name: "house-voice".into(), load: SkillLoad::Always, ..ds.clone() };
        let pool = vec![ds.clone(), always];
        let names = |v: Vec<Skill>| v.into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(autoload(&pool, Some(&builtin("explain")))), ["house-voice"]);
        assert_eq!(names(autoload(&pool, Some(&builtin("write-content")))), ["design-sense", "house-voice"]);
    }

    #[test]
    fn a_loaded_skill_takes_no_scope_or_tools_and_load_is_checked() {
        let p = parse_skill(
            "---\nname: x\ndescription: X.\nload: design\ntools: [node.rename]\n---\nHi",
            SkillSource::User,
            None,
        )
        .unwrap_err();
        assert_eq!(p[0].line, Some(4), "{p:?}");
        let p = parse_skill("---\nname: x\ndescription: X.\nload: sometimes\n---\nHi", SkillSource::User, None)
            .unwrap_err();
        assert!(p[0].message.contains("manual, design or always"), "{p:?}");
        let s = parse_skill("---\nname: x\ndescription: X.\n---\nHi", SkillSource::User, None).unwrap();
        assert_eq!(s.load, SkillLoad::Manual);
    }

    #[test]
    fn only_explicit_rule_settings_affect_automatic_guidance() {
        let ds = builtin("design-sense");
        let ids = ds.instructions.lines().filter_map(rule_id).collect::<Vec<_>>();
        assert!(ids.len() >= 30, "{ids:?}");
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "rule ids are unique");
        for id in ["read-measure", "read-contrast", "grp-rule", "act-primary", "hon-dark"] {
            assert!(ids.contains(&id), "{id}");
        }
        let full = ds.loaded_block(&DesignSenseConfig::default());
        assert!(full.starts_with("\n\n## Skill: design-sense\n") && full.contains("[read-measure] Long text"));
        // Kept small: it is read on every design run (≈4 characters per token).
        assert!(full.len() / 4 < 1300, "{} characters", full.len());
        let rules = DesignSenseConfig {
            off: vec![RuleNote {
                rule: "read-measure".into(),
                note: "Wide on purpose".into(),
                date: "2026-10-15".into(),
            }],
            kept: vec![RuleNote {
                rule: "grp-rule".into(),
                note: "Kept the faint separators [grp-rule].".into(),
                date: "2026-10-15".into(),
            }],
        };
        let block = ds.loaded_block(&rules);
        assert!(!block.contains("- [read-measure]") && block.contains("- [read-size]"), "only the rule is gone");
        assert!(!block.contains("Kept the faint separators") && block.contains("- [grp-rule]"));
        assert!(!block.contains("Wide on purpose"));
        // Kept notes of rules other skills declare stay out.
        let other = DesignSenseConfig {
            kept: vec![RuleNote { rule: "zz-other".into(), ..Default::default() }],
            ..Default::default()
        };
        assert_eq!(ds.loaded_block(&other), full);
    }
}
