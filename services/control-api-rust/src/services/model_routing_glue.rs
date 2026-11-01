//! Gateway-mode exports: where the launcher points each agent. Filled by package R05.

use uuid::Uuid;

use super::ServiceContext;
use crate::error::ApiError;

/// Write the gateway exports.
pub async fn apply_gateway(ctx: &ServiceContext, environment_id: Uuid, sandbox_id: Uuid) -> Result<(), ApiError> {
    let _ = (ctx, environment_id, sandbox_id);
    Ok(())
}
