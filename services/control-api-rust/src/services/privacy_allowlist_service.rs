//! Exempt a found value by its fingerprint. Filled by package P04.

use uuid::Uuid;

use super::ServiceContext;
use crate::error::ApiError;

/// The active (detector, fingerprint) pairs one sandbox inherits.
pub async fn allowed(ctx: &ServiceContext, environment_id: Uuid, sandbox_id: Option<Uuid>) -> Result<std::collections::HashSet<(String, String)>, ApiError> {
    let _ = (ctx, environment_id, sandbox_id);
    Ok(std::collections::HashSet::new())
}
