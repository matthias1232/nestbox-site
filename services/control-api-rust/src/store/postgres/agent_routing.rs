//! Rows of `sandbox_agent_routing`: whether a sandbox sends subscription model
//! traffic through the accounting proxy (ADR 0059).
//!
//! The table has one row per sandbox that was switched, not one row per sandbox
//! that exists: a missing row means "never switched", and the service supplies the
//! default. That keeps a create path free of a second write.

use sqlx::Row;
use uuid::Uuid;

use super::super::TenantScope;
use crate::error::StoreError;

/// The stored choice of one sandbox, or `None` when it was never switched.
pub async fn get(scope: &mut TenantScope<'_>, sandbox_id: Uuid) -> Result<Option<bool>, StoreError> {
    let row = sqlx::query(
        "SELECT subscription_via_accounting FROM sandbox_agent_routing
          WHERE environment_id = $1 AND sandbox_id = $2",
    )
    .bind(scope.environment_id())
    .bind(sandbox_id)
    .fetch_optional(scope.connection())
    .await?;
    match row {
        Some(row) => Ok(Some(row.try_get("subscription_via_accounting")?)),
        None => Ok(None),
    }
}

/// Store the choice of one sandbox (insert or update).
///
/// The environment comes from the scope, so a row can never claim a tenant other
/// than the one the caller is bound to.
pub async fn set(scope: &mut TenantScope<'_>, sandbox_id: Uuid, value: bool) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO sandbox_agent_routing (environment_id, sandbox_id, subscription_via_accounting)
         VALUES ($1, $2, $3)
         ON CONFLICT (sandbox_id) DO UPDATE
            SET subscription_via_accounting = EXCLUDED.subscription_via_accounting,
                updated_at = now()",
    )
    .bind(scope.environment_id())
    .bind(sandbox_id)
    .bind(value)
    .execute(scope.connection())
    .await?;
    Ok(())
}
