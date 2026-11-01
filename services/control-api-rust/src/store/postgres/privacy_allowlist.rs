//! Rows of `privacy_allowlist`: the (detector, fingerprint) pairs somebody has
//! exempted (ADR 0062).
//!
//! A pair is allowlisted for one sandbox or for the whole environment, and
//! optionally only until a moment. Every read here returns only the rows that can
//! apply to one sandbox — its own plus the environment's — so the inheritance rule
//! cannot be widened by a query that forgot a filter, and no statement can see
//! another tenant's rows: `environment_id` is bound from the scope on every one.
//!
//! Nothing here stores a found value. A row carries the detector, a SHA-256
//! fingerprint and a reason, and the table has no column that could hold the value
//! itself, so the rule survives a caller that forgets it.

use chrono::{DateTime, Utc};
use sqlx::Row;
use uuid::Uuid;

use super::super::TenantScope;
use crate::error::StoreError;

/// The columns of one entry, named so a schema change is a mapping error here
/// rather than a silently swapped field.
const ENTRY_COLUMNS: &str = "id, environment_id, sandbox_id, detector, value_fingerprint, \
     destination, reason, expires_at, created_by, created_at";

/// One allowlist entry.
///
/// `sandbox_id` is `None` for an entry that applies to every sandbox of the
/// environment, `expires_at` is `None` for one that never expires.
#[derive(Debug, Clone)]
pub struct AllowlistEntry {
    /// The entry's id; what the console deletes by.
    pub id: Uuid,
    /// The tenant the entry belongs to.
    pub environment_id: Uuid,
    /// The sandbox it is for, or `None` for every sandbox of the environment.
    pub sandbox_id: Option<Uuid>,
    /// The detector this fingerprint was found by.
    pub detector: String,
    /// SHA-256 of the exempted value, lowercase hex.
    pub value_fingerprint: String,
    /// Where the content was going, when the entry was narrowed to one place.
    pub destination: Option<String>,
    /// Why it was allowed.
    pub reason: String,
    /// When it stops applying, or `None` for good.
    pub expires_at: Option<DateTime<Utc>>,
    /// Who allowed it; `None` once that user is deleted.
    pub created_by: Option<Uuid>,
    /// When the row was written.
    pub created_at: DateTime<Utc>,
}

/// One entry to write.
///
/// A fingerprint rather than a value, which is the point of the type: it cannot
/// express a write of the content even if a caller wanted one.
pub struct NewAllowlistEntry<'a> {
    /// The sandbox the entry is for, or `None` for the whole environment.
    pub sandbox_id: Option<Uuid>,
    /// The detector this fingerprint was found by.
    pub detector: &'a str,
    /// SHA-256 of the value, lowercase hex.
    pub value_fingerprint: &'a str,
    /// Where the content was going, when the caller narrowed it to one destination.
    pub destination: Option<&'a str>,
    /// Why it was allowed; 3 to 500 characters, checked by the schema.
    pub reason: &'a str,
    /// When the entry stops applying, or `None` for good.
    pub expires_at: Option<DateTime<Utc>>,
    /// Who allowed it.
    pub created_by: Option<Uuid>,
}

/// Map one row to an entry.
fn row_to_entry(row: &sqlx::postgres::PgRow) -> Result<AllowlistEntry, StoreError> {
    Ok(AllowlistEntry {
        id: row.try_get("id")?,
        environment_id: row.try_get("environment_id")?,
        sandbox_id: row.try_get("sandbox_id")?,
        detector: row.try_get("detector")?,
        value_fingerprint: row.try_get("value_fingerprint")?,
        destination: row.try_get("destination")?,
        reason: row.try_get("reason")?,
        expires_at: row.try_get("expires_at")?,
        created_by: row.try_get("created_by")?,
        created_at: row.try_get("created_at")?,
    })
}

/// The entries of one sandbox, or every entry of the environment.
///
/// A sandbox's list is what applies to it: its own rows and the environment's,
/// because an operator looking at a sandbox needs to see both to explain why a
/// value passed.
pub async fn list(
    scope: &mut TenantScope<'_>,
    sandbox_id: Option<Uuid>,
) -> Result<Vec<AllowlistEntry>, StoreError> {
    let sql = format!(
        "SELECT {ENTRY_COLUMNS} FROM privacy_allowlist
          WHERE environment_id = $1
            AND ($2::uuid IS NULL OR sandbox_id IS NULL OR sandbox_id = $2::uuid)
          ORDER BY created_at DESC, id DESC"
    );
    let rows = sqlx::query(&sql)
        .bind(scope.environment_id())
        .bind(sandbox_id)
        .fetch_all(scope.connection())
        .await?;
    rows.iter().map(row_to_entry).collect()
}

/// One entry, or `None` when it does not exist in this environment.
///
/// The caller needs the row before it can check the right permission: whether an
/// entry is an environment or a sandbox decision only the row knows.
pub async fn find(
    scope: &mut TenantScope<'_>,
    id: Uuid,
) -> Result<Option<AllowlistEntry>, StoreError> {
    let sql = format!(
        "SELECT {ENTRY_COLUMNS} FROM privacy_allowlist WHERE environment_id = $1 AND id = $2"
    );
    let row = sqlx::query(&sql)
        .bind(scope.environment_id())
        .bind(id)
        .fetch_optional(scope.connection())
        .await?;
    match row {
        Some(row) => Ok(Some(row_to_entry(&row)?)),
        None => Ok(None),
    }
}

/// Write one entry and return it as the API shows it.
///
/// Returning the stored row rather than echoing the request means the console
/// displays what the database accepted, including the generated id and time.
pub async fn insert(
    scope: &mut TenantScope<'_>,
    entry: NewAllowlistEntry<'_>,
) -> Result<AllowlistEntry, StoreError> {
    let sql = format!(
        "INSERT INTO privacy_allowlist
            (environment_id, sandbox_id, detector, value_fingerprint, destination, reason,
             expires_at, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING {ENTRY_COLUMNS}"
    );
    let row = sqlx::query(&sql)
        .bind(scope.environment_id())
        .bind(entry.sandbox_id)
        .bind(entry.detector)
        .bind(entry.value_fingerprint)
        .bind(entry.destination)
        .bind(entry.reason)
        .bind(entry.expires_at)
        .bind(entry.created_by)
        .fetch_one(scope.connection())
        .await?;
    row_to_entry(&row)
}

/// Delete one entry, reporting whether it existed.
///
/// `false` is not an error here: the service turns it into the 404, and the same
/// statement serves a console retry that arrives after a first successful call.
pub async fn delete(scope: &mut TenantScope<'_>, id: Uuid) -> Result<bool, StoreError> {
    let result = sqlx::query("DELETE FROM privacy_allowlist WHERE environment_id = $1 AND id = $2")
        .bind(scope.environment_id())
        .bind(id)
        .execute(scope.connection())
        .await?;
    Ok(result.rows_affected() > 0)
}

/// The unexpired pairs that apply to one sandbox.
///
/// `now()` is the database's clock, not the process's, so an entry written on one
/// API replica expires in the same instant for the filter that reads it on
/// another. The pairs are what the inspection path hashes a found value against.
pub async fn active_pairs(
    scope: &mut TenantScope<'_>,
    sandbox_id: Option<Uuid>,
) -> Result<Vec<(String, String)>, StoreError> {
    let rows = sqlx::query(
        "SELECT detector, value_fingerprint FROM privacy_allowlist
          WHERE environment_id = $1
            AND (expires_at IS NULL OR expires_at > now())
            AND ($2::uuid IS NULL OR sandbox_id IS NULL OR sandbox_id = $2::uuid)",
    )
    .bind(scope.environment_id())
    .bind(sandbox_id)
    .fetch_all(scope.connection())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push((row.try_get("detector")?, row.try_get("value_fingerprint")?));
    }
    Ok(out)
}

/// What an incident can contribute to an allowlist entry.
///
/// Deliberately smaller than the incident: the allow needs the sandbox it belongs
/// to, what fired, the fingerprint, and where the content went. Nothing here is
/// content, and the masked excerpt is not read either.
#[derive(Debug, Clone)]
pub struct AllowableIncident {
    /// The incident's id, which the reason quotes and the audit names.
    pub id: Uuid,
    /// The sandbox the content belonged to; also its owner's permission anchor.
    pub sandbox_id: Uuid,
    /// What fired.
    pub detector: String,
    /// SHA-256 of the value, when the detector produced one.
    pub value_fingerprint: Option<String>,
    /// Where the content was going, carried onto the entry.
    pub destination: Option<String>,
}

/// One incident, or `None` when it does not exist in this environment.
pub async fn incident(
    scope: &mut TenantScope<'_>,
    id: Uuid,
) -> Result<Option<AllowableIncident>, StoreError> {
    let row = sqlx::query(
        "SELECT id, sandbox_id, detector, value_fingerprint, destination
           FROM privacy_incidents
          WHERE environment_id = $1 AND id = $2",
    )
    .bind(scope.environment_id())
    .bind(id)
    .fetch_optional(scope.connection())
    .await?;
    match row {
        Some(row) => Ok(Some(AllowableIncident {
            id: row.try_get("id")?,
            sandbox_id: row.try_get("sandbox_id")?,
            detector: row.try_get("detector")?,
            value_fingerprint: row.try_get("value_fingerprint")?,
            destination: row.try_get("destination")?,
        })),
        None => Ok(None),
    }
}
