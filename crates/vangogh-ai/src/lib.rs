//! vanGogh's AI runtime (docs/16, docs/17).

pub mod agent;
pub mod check;
pub mod code;
pub mod codegen;
pub mod completion;
pub mod context;
pub mod context_use;
mod driver;
pub mod ds;
pub mod eval_report;
pub mod evals;
pub mod find;
pub mod fonts;
pub mod history;
pub mod lint;
pub mod personal;
pub mod picture;
pub use vangogh_runtime::{controls, messages, provider};
pub mod outline;
pub mod reference_ds;
pub mod research;
pub mod skills;
pub mod snapshot;
pub mod tools;
pub mod verify;

pub use agent::{
    Agent, Attachment, CallOutcome, Closing, FinishGate, RequestStat, RunConfig, RunEvent, RunOutcome, Spent, Step,
    Stop, call_tool,
};
pub use context_use::{ContextUse, WindowSource};
pub use provider::{Provider, ProviderError, SendCtx, run_tag};
pub use skills::{Skill, SkillMode, SkillProblem, SkillScope, SkillSource};
pub use tools::Toolset;

#[cfg(test)]
mod tests;
