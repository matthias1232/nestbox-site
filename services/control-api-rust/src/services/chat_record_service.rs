//! Chat records with before/after, original encrypted. Filled by package P06.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Store one record from the accounting proxy.
pub async fn record(ctx: &ServiceContext, input: serde_json::Value) -> Result<(), ApiError> {
    let _ = (ctx, input);
    Ok(())
}

/// The records of one sandbox.
pub async fn list(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid, cursor: Option<String>, limit: i64) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, cursor, limit);
    Err(ApiError::not_implemented("chat_record_service"))
}

/// One record with the original for permitted viewers.
pub async fn get(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid, chat_id: Uuid) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, chat_id);
    Err(ApiError::not_implemented("chat_record_service"))
}

/// Delete records past retention.
pub async fn purge(ctx: &ServiceContext) -> Result<u64, ApiError> {
    let _ = (ctx);
    Ok(0)
}
