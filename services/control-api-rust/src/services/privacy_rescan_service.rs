//! Re-scan chat histories with a local model. Filled by package P07.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Queue a job.
pub async fn start(ctx: &ServiceContext, principal: &Principal, request: serde_json::Value) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, request);
    Err(ApiError::not_implemented("privacy_rescan_service"))
}

/// The jobs.
pub async fn list(ctx: &ServiceContext, principal: &Principal, sandbox_id: Option<Uuid>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id);
    Err(ApiError::not_implemented("privacy_rescan_service"))
}

/// Work off one queued job.
pub async fn run_queued(ctx: &ServiceContext) -> Result<(), ApiError> {
    let _ = (ctx);
    Ok(())
}
