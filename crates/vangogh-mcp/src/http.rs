//! [`Backend`] over a running `vangogh-server` (docs/api/local-server-api.md).
//!
//! Endpoints: `GET /api/files`, `/api/files/:id/document`, `/api/commands`, `/api/projects`,
//! `/api/projects/:id/ai-policy`, `/api/files/:id/runs/:runId`; `POST /api/projects`,
//! `/api/projects/:id/files`, `/api/files/:id/export`; and the external runs: `GET` and
//! `POST /api/files/:id/runs`, `…/runs/:runId/calls`, `…/finish`, `…/accept`, `…/reject`, `…/cancel`.

use crate::backend::{
    AiPolicy, Backend, BackendError, BackendResult, CallsResult, Decision, Export, ExportFormat, FileMeta, Project,
    RunInfo, RunStarted, StartRun, ToolCall,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;
use vangogh_commands::CommandInfo;
use vangogh_schema::Document;

/// Default `vangogh-server` address.
pub const DEFAULT_SERVER: &str = "http://127.0.0.1:7410";

/// The longest vanGogh may take to answer one request.
const ANSWER_WITHIN: Duration = Duration::from_secs(300);

pub struct HttpBackend {
    base: String,
    client: Result<reqwest::Client, reqwest::Error>,
}

impl HttpBackend {
    pub fn new(base_url: impl Into<String>) -> HttpBackend {
        let base = base_url.into().trim_end_matches('/').to_string();
        let client = vangogh_ai::provider::endpoint_client_builder(&base)
            .connect_timeout(Duration::from_secs(5))
            .timeout(ANSWER_WITHIN)
            .build();
        HttpBackend { base, client }
    }

    fn client(&self) -> BackendResult<&reqwest::Client> {
        self.client.as_ref().map_err(|error| {
            let reason = std::error::Error::source(error).unwrap_or(error);
            BackendError::new("unreachable", format!("Cannot initialize the HTTP client. {reason}"))
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api{path}", self.base)
    }

    fn unreachable(&self, e: impl std::fmt::Display) -> BackendError {
        BackendError::new(
            "unreachable",
            format!(
                "vanGogh isn't reachable at {} ({e}). Start it (`pnpm dev:server`, or `vangogh-server`) and try again.",
                self.base
            ),
        )
    }

    async fn failure(&self, path: &str, resp: reqwest::Response) -> BackendError {
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        let code = body["error"]["code"].as_str().unwrap_or("http_error").to_string();
        let message = body["error"]["message"].as_str().map(str::to_string).unwrap_or_else(|| status.to_string());
        if (status.as_u16() == 404 && message == "no such endpoint") || status.as_u16() == 405 {
            return BackendError::new(
                "unsupported",
                format!(
                    "this vanGogh server has no {path} endpoint yet (external runs need a newer vangogh-server; see the vangogh-mcp README)"
                ),
            );
        }
        BackendError::new(code, message)
    }

    async fn read<T: DeserializeOwned>(&self, path: &str, resp: reqwest::Response) -> BackendResult<T> {
        if !resp.status().is_success() {
            return Err(self.failure(path, resp).await);
        }
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        serde_json::from_value(body)
            .map_err(|e| BackendError::new("protocol", format!("unexpected response from {path}: {e}")))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> BackendResult<T> {
        let resp = self.client()?.get(self.url(path)).send().await.map_err(|e| self.unreachable(e))?;
        self.read(path, resp).await
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> BackendResult<T> {
        let resp = self.client()?.post(self.url(path)).json(body).send().await.map_err(|e| self.unreachable(e))?;
        self.read(path, resp).await
    }
}

impl Backend for HttpBackend {
    fn describe(&self) -> String {
        self.base.clone()
    }

    async fn files(&self) -> BackendResult<Vec<FileMeta>> {
        self.get("/files").await
    }

    async fn projects(&self) -> BackendResult<Vec<Project>> {
        self.get("/projects").await
    }

    async fn create_project(&self, name: &str) -> BackendResult<Project> {
        self.post("/projects", &json!({ "name": name })).await
    }

    async fn create_file(&self, project_id: &str, name: &str) -> BackendResult<FileMeta> {
        self.post(&format!("/projects/{project_id}/files"), &json!({ "name": name })).await
    }

    async fn export(&self, file_id: &str, export: &Export) -> BackendResult<Vec<u8>> {
        let mut body = json!({ "ids": export.ids });
        if let Some(run) = &export.run {
            body["run"] = run.as_str().into();
        }
        let mut path = format!("/files/{file_id}/export");
        match export.format {
            ExportFormat::Pdf => path.push_str("/pdf"),
            image => {
                body["format"] = if image == ExportFormat::Png { "png" } else { "jpg" }.into();
                body["scale"] = export.scale.into();
            }
        }
        let resp = self.client()?.post(self.url(&path)).json(&body).send().await.map_err(|e| self.unreachable(e))?;
        if !resp.status().is_success() {
            return Err(self.failure(&path, resp).await);
        }
        Ok(resp.bytes().await.map_err(|e| self.unreachable(e))?.to_vec())
    }

    async fn document(&self, file_id: &str) -> BackendResult<Document> {
        self.get(&format!("/files/{file_id}/document")).await
    }

    async fn commands(&self) -> BackendResult<Vec<CommandInfo>> {
        self.get("/commands").await
    }

    async fn ai_policy(&self, project_id: &str) -> BackendResult<AiPolicy> {
        self.get(&format!("/projects/{project_id}/ai-policy")).await
    }

    async fn lint_config(&self, project_id: &str) -> BackendResult<vangogh_lint::Config> {
        let v: Value = self.get(&format!("/projects/{project_id}/lint-config")).await?;
        serde_json::from_value(v["config"].clone())
            .map_err(|e| BackendError::new("protocol", format!("unexpected lint config: {e}")))
    }

    type Link = reqwest::Response;

    /// The answer is the response's first line. The rest stays open while the run works, so only
    /// the answer has a time limit.
    async fn start_run(&self, file_id: &str, req: &StartRun) -> BackendResult<(RunStarted, Self::Link)> {
        let path = format!("/files/{file_id}/runs");
        let mut body = serde_json::to_value(req).expect("requests serialize");
        body["attached"] = true.into();
        let request = self.client()?.post(self.url(&path)).timeout(Duration::MAX).json(&body);
        let answer = async {
            let mut resp = request.send().await.map_err(|e| self.unreachable(e))?;
            if !resp.status().is_success() {
                return Err(self.failure(&path, resp).await);
            }
            let mut line = Vec::new();
            while !line.ends_with(b"\n") {
                let Some(more) = resp.chunk().await.map_err(|e| self.unreachable(e))? else { break };
                line.extend_from_slice(&more);
            }
            let started = serde_json::from_slice(&line)
                .map_err(|e| BackendError::new("protocol", format!("unexpected response from {path}: {e}")))?;
            Ok((started, resp))
        };
        tokio::time::timeout(ANSWER_WITHIN, answer).await.map_err(|_| self.unreachable("no answer"))?
    }

    async fn waiting_runs(&self, file_id: &str, agent: &str) -> BackendResult<Vec<RunInfo>> {
        let path = format!("/files/{file_id}/runs");
        let url =
            reqwest::Url::parse_with_params(&self.url(&path), [("agent", agent)]).map_err(|e| self.unreachable(e))?;
        let resp = self.client()?.get(url).send().await.map_err(|e| self.unreachable(e))?;
        let v: Value = self.read(&path, resp).await?;
        serde_json::from_value(v["runs"].clone())
            .map_err(|e| BackendError::new("protocol", format!("unexpected runs response: {e}")))
    }

    async fn call_tools(&self, file_id: &str, run_id: &str, calls: &[ToolCall]) -> BackendResult<CallsResult> {
        self.post(&format!("/files/{file_id}/runs/{run_id}/calls"), &json!({ "calls": calls })).await
    }

    async fn finish_run(
        &self,
        file_id: &str,
        run_id: &str,
        submission: &vangogh_ai::completion::Submission,
    ) -> BackendResult<RunInfo> {
        let v: Value = self.post(&format!("/files/{file_id}/runs/{run_id}/finish"), &json!(submission)).await?;
        serde_json::from_value(v["run"].clone())
            .map_err(|e| BackendError::new("protocol", format!("unexpected finish response: {e}")))
    }

    async fn get_run(&self, file_id: &str, run_id: &str) -> BackendResult<RunInfo> {
        let v: Value = self.get(&format!("/files/{file_id}/runs/{run_id}/status")).await?;
        serde_json::from_value(v["run"].clone())
            .map_err(|e| BackendError::new("protocol", format!("unexpected run response: {e}")))
    }

    async fn review(&self, file_id: &str, run_id: &str, decision: Decision, only: Option<Value>) -> BackendResult<()> {
        // The agent's own review endpoints: vanGogh checks there what an agent may do (H1 S14).
        let step = match decision {
            Decision::Accept => "accept",
            Decision::Reject => "reject",
            Decision::Cancel => "cancel",
        };
        let body = match only {
            Some(only) => json!({ "only": only }),
            None => json!({}),
        };
        let _: Value = self.post(&format!("/files/{file_id}/runs/{run_id}/{step}"), &body).await?;
        Ok(())
    }
}
