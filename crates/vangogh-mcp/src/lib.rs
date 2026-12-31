//! vanGogh's MCP server (docs/12 § Phase 8, docs/16 § Safety model, docs/17 § Tool set).
//!
//! External MCP clients design in vanGogh with the same tools as the
//! in-app AI — generated from the command registry — and under the same rules: every change is
//! made inside a tracked run, staged in a draft that people see live and review, attributed to
//! the agent (`Agent{runId}`), and limited to the session's scope.
//!
//! - [`McpServer`]: the protocol (JSON-RPC 2.0, MCP stdio transport) and the agent session.
//! - [`Backend`]: the port to a running `vangogh-server`; [`HttpBackend`] talks to it over its
//!   local API (the protocol tests use an in-memory one).
//! - [`Exports`]: the folder a session may save pictures in.
//! - [`tools::Catalog`]: the tool list (design tools, reads, workspace and run control).

pub mod backend;
pub mod exports;
pub mod http;
pub mod jsonrpc;
pub mod server;
pub mod tools;

pub use backend::{Backend, BackendError, RunMode};
pub use exports::Exports;
pub use http::{DEFAULT_SERVER, HttpBackend};
pub use server::{McpServer, PROTOCOL_VERSIONS, SessionConfig};
