//! Explicit, process-local access to metered providers. No credential goes
//! into workspace preferences, project files, chat history or diagnostics.
use super::*;
use crate::error::{ApiError, ApiResult};
use axum::http::StatusCode;
use vangogh_ai::controls::BillingRequest;

impl AiService {
    pub(crate) async fn configure_billing(&self, name: &str, request: BillingRequest) -> ApiResult<()> {
        if request.allow_metered != request.source.is_some() {
            return Err(ApiError::bad_request("Confirm metered use for the selected account."));
        }
        let runtime = self.runtimes.get(Some(name))?;
        // Retain the chosen billing authority through every turn of a live
        // task. The other provider remains independent and usable.
        let _exclusive = runtime.workers.try_acquire_many(runtime.capacity).map_err(|_| {
            ApiError::new(
                StatusCode::CONFLICT,
                "agent_busy",
                "Finish or stop this agent’s work before changing billing.",
            )
        })?;
        let (controls, provider) = runtime.connection.controls()?;
        controls.billing(provider, request).await.map_err(provider::control_error)?;
        *runtime.discovery.lock().unwrap() = None;
        Ok(())
    }
}
