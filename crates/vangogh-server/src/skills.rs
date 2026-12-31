//! Skills available to a project (docs/16 § Skills): built-in ones, the user's
//! (`~/.vangogh/skills/<name>/SKILL.md`) and the project's (`<project>/.vangogh/skills/<name>/SKILL.md`).
//! A project skill overrides a user skill of the same name, which overrides a built-in one.

use crate::error::{ApiError, ApiResult};
use crate::workspace::Workspace;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;
use vangogh_ai::skills::SkillLoad;
use vangogh_ai::skills::{SkillProblem, builtin_skills, parse_skill, valid_name};
use vangogh_ai::{Skill, SkillMode, SkillScope, SkillSource, Toolset};

/// A skill as listed in the Skills panel. Invalid user/project skills are listed too (named
/// after their folder) with their problems, so they can be fixed.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub scope: SkillScope,
    pub mode: SkillMode,
    pub tools: Option<Vec<String>>,
    pub source: SkillSource,
    /// When it joins runs: invoked, or loaded by the server (design runs, every run).
    pub load: SkillLoad,
    /// The lower-precedence skill this one hides (a project copy of a built-in, say).
    pub overrides: Option<SkillSource>,
    pub valid: bool,
    pub problems: Vec<SkillProblem>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkillDetail {
    #[serde(flatten)]
    pub info: SkillInfo,
    /// The SKILL.md text.
    pub content: String,
}

struct Found {
    info: SkillInfo,
    content: String,
    skill: Option<Skill>,
}

pub struct SkillsStore {
    ws: Arc<Workspace>,
    user_dir: Option<PathBuf>,
    tools: Arc<Toolset>,
}

impl SkillsStore {
    /// `user_dir` is `~/.vangogh` (its `skills/` folder holds the user's skills); `None` = no user skills.
    pub fn new(ws: Arc<Workspace>, user_dir: Option<PathBuf>, tools: Arc<Toolset>) -> SkillsStore {
        SkillsStore { ws, user_dir, tools }
    }

    fn found(&self, name: String, content: String, source: SkillSource) -> Found {
        match parse_skill(&content, source, Some(&self.tools)) {
            Ok(skill) => {
                let mut problems = vec![];
                if skill.name != name {
                    problems.push(SkillProblem {
                        line: Some(2),
                        message: format!("the folder is named {name:?} but the skill says name: {}", skill.name),
                    });
                }
                Found {
                    info: SkillInfo {
                        name,
                        description: skill.description.clone(),
                        scope: skill.scope,
                        mode: skill.mode,
                        tools: skill.tools.clone(),
                        source,
                        load: skill.load,
                        overrides: None,
                        valid: problems.is_empty(),
                        problems: problems.clone(),
                    },
                    content,
                    skill: problems.is_empty().then_some(skill),
                }
            }
            Err(problems) => Found {
                info: SkillInfo {
                    name,
                    description: String::new(),
                    scope: SkillScope::Selection,
                    mode: SkillMode::Suggest,
                    tools: None,
                    source,
                    load: SkillLoad::Manual,
                    overrides: None,
                    valid: false,
                    problems,
                },
                content,
                skill: None,
            },
        }
    }

    fn read_dir(&self, dir: &Path, source: SkillSource) -> Vec<Found> {
        let Ok(read) = std::fs::read_dir(dir) else { return vec![] };
        let mut out: Vec<Found> = read
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let path = e.path().join("SKILL.md");
                let content = if matches!(source, SkillSource::Project) {
                    String::from_utf8(crate::metadata::bytes(&path).ok()?).ok()?
                } else {
                    std::fs::read_to_string(path).ok()?
                };
                Some(self.found(name, content, source))
            })
            .collect();
        out.sort_by(|a, b| a.info.name.cmp(&b.info.name));
        out
    }

    async fn project_dir(&self, project_id: &str) -> ApiResult<PathBuf> {
        let dir = self.ws.project_meta_dir(project_id).await?.join("skills");
        crate::metadata::check_records_directory(&dir)?;
        Ok(dir)
    }

    /// Every skill the project sees, highest precedence first for each name.
    async fn all(&self, project_id: &str) -> ApiResult<Vec<Found>> {
        let mut layers: Vec<Vec<Found>> =
            vec![self.read_dir(&self.project_dir(project_id).await?, SkillSource::Project)];
        if let Some(u) = &self.user_dir {
            layers.push(self.read_dir(&u.join("skills"), SkillSource::User));
        }
        layers.push(
            builtin_skills()
                .into_iter()
                .map(|(s, text)| self.found(s.name.clone(), text.to_string(), SkillSource::Builtin))
                .collect(),
        );
        let mut out: Vec<Found> = vec![];
        for layer in layers {
            for f in layer {
                if let Some(winner) = out.iter_mut().find(|o| o.info.name == f.info.name) {
                    winner.info.overrides.get_or_insert(f.info.source);
                } else {
                    out.push(f);
                }
            }
        }
        Ok(out)
    }

    pub async fn list(&self, project_id: &str) -> ApiResult<Vec<SkillInfo>> {
        Ok(self.all(project_id).await?.into_iter().map(|f| f.info).collect())
    }

    pub async fn get(&self, project_id: &str, name: &str) -> ApiResult<SkillDetail> {
        self.all(project_id)
            .await?
            .into_iter()
            .find(|f| f.info.name == name)
            .map(|f| SkillDetail { info: f.info, content: f.content })
            .ok_or_else(|| ApiError::not_found(format!("skill {name:?} not found")))
    }

    /// The valid skill a run should follow.
    pub async fn resolve(&self, project_id: &str, name: &str) -> ApiResult<Skill> {
        let f = self
            .all(project_id)
            .await?
            .into_iter()
            .find(|f| f.info.name == name)
            .ok_or_else(|| ApiError::not_found(format!("there's no skill called /{name}")))?;
        let skill = f.skill.ok_or_else(|| {
            let first = f.info.problems.first().map(|p| p.message.clone()).unwrap_or_default();
            ApiError::bad_request(format!("the skill /{name} has problems: {first}"))
        })?;
        if skill.name == vangogh_ai::research::SKILL {
            return Err(ApiError::bad_request(format!(
                "/{name} runs as a research session: start it from Sessions ▸ New ▸ Research"
            )));
        }
        if skill.load != SkillLoad::Manual {
            return Err(ApiError::bad_request(format!(
                "/{name} isn't run on its own: it joins design runs by itself (turn off single rules in the project's design-sense settings)"
            )));
        }
        Ok(skill)
    }

    /// The skill research runs follow (a project or user copy overrides the built-in one).
    pub async fn research_skill(&self, project_id: &str) -> ApiResult<Skill> {
        let name = vangogh_ai::research::SKILL;
        let f = self.all(project_id).await?.into_iter().find(|f| f.info.name == name);
        f.and_then(|f| f.skill)
            .ok_or_else(|| ApiError::bad_request(format!("the skill /{name} has problems; fix it in the Skills panel")))
    }

    /// The valid skills that join runs by themselves (`load: design` or `always`), after
    /// precedence: a project copy of `design-sense` replaces the built-in one.
    pub async fn loaded(&self, project_id: &str) -> ApiResult<Vec<Skill>> {
        // (An invalid copy loads nothing; its problems show in the Skills panel.)
        Ok(self
            .all(project_id)
            .await?
            .into_iter()
            .filter_map(|f| f.skill)
            .filter(|s| s.load != SkillLoad::Manual)
            .collect())
    }

    pub fn validate(&self, content: &str) -> Vec<SkillProblem> {
        parse_skill(content, SkillSource::Project, Some(&self.tools)).err().unwrap_or_default()
    }

    /// Save a project skill (creating or replacing `<project>/.vangogh/skills/<name>/SKILL.md`).
    pub async fn save(&self, project_id: &str, name: &str, content: &str) -> ApiResult<SkillDetail> {
        if !valid_name(name) {
            return Err(ApiError::bad_request("skill names are lowercase words joined by - (e.g. make-responsive)"));
        }
        match parse_skill(content, SkillSource::Project, Some(&self.tools)) {
            Err(problems) => {
                let p = &problems[0];
                let at = p.line.map(|l| format!("line {l}: ")).unwrap_or_default();
                return Err(ApiError::bad_request(format!("{at}{}", p.message)));
            }
            Ok(s) if s.name != name => {
                return Err(ApiError::bad_request(format!(
                    "the skill says name: {}, but it's being saved as {name}",
                    s.name
                )));
            }
            Ok(_) => {}
        }
        let dir = self.project_dir(project_id).await?.join(name);
        let path = dir.join("SKILL.md");
        crate::workspace::prepare_records(&path)?;
        crate::metadata::replace(&path, content.as_bytes())?;
        self.get(project_id, name).await
    }

    /// Delete a project skill (built-in and user skills can't be deleted from a project).
    pub async fn delete(&self, project_id: &str, name: &str) -> ApiResult<()> {
        if !valid_name(name) {
            return Err(ApiError::not_found(format!("skill {name:?} not found")));
        }
        let dir = self.project_dir(project_id).await?.join(name);
        crate::metadata::open(&dir.join("SKILL.md")).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::not_found(format!("{name} is not a project skill"))
            } else {
                e.into()
            }
        })?;
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
