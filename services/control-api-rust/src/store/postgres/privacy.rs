//! Privacy settings and incidents (`0056_privacy_layer.sql`, `0079_review_fixes.sql`).
//!
//! Two aggregates, one file because they are one subject: the policy row a
//! sandbox inherits and the evidence rows of what that policy did. Both are
//! tenant-scoped and both are read through [`TenantScope`], so the database's
//! row-level security and the `environment_id` bind agree on every statement.
//!
//! Nothing here ever writes a matched value. `insert_incident` takes a masked
//! excerpt, a SHA-256 fingerprint and the invented replacement, and the schema
//! has no column that could hold anything else — the rule survives a caller that
//! forgets it.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use sqlx::Row;
use uuid::Uuid;

use super::super::TenantScope;
use crate::domain::privacy::{
    Action, Detector, IncidentAction, PrivacyIncident, PrivacyMode, PrivacySettings,
};
use crate::error::StoreError;

/// The settings columns, named so a schema change is a mapping error rather than
/// a silently swapped field.
const SETTINGS_COLUMNS: &str = "sandbox_id, mode, detectors, actions, \
     block_cloud_egress, retention_days, allow_reveal, keep_chats, \
     chat_retention_days, fail_closed, max_inspect_bytes, updated_by, updated_at";

/// One incident, joined with its sandbox's name for the list.
///
/// The join is `LEFT` on purpose: an incident whose sandbox was deleted still
/// exists as evidence until retention removes it, and a list that hides it would
/// hide exactly the rows an investigation wants.
const INCIDENT_SELECT: &str = "SELECT i.id, i.environment_id, i.sandbox_id, \
     s.name AS sandbox_name, i.detector, i.action, i.configured_action, i.severity, \
     i.masked_value, i.value_fingerprint, i.replacement, i.destination, i.direction, \
     i.cloud_delivery, i.request_id, i.conversation, i.node_id, i.source, \
     COALESCE(i.reveal_until > now(), false) AS revealable, i.created_at \
     FROM privacy_incidents i \
     LEFT JOIN sandboxes s ON s.id = i.sandbox_id AND s.environment_id = i.environment_id";

/// What an action filter means.
///
/// A closed set, because the column is interpolated into the statement. Two
/// questions a reader actually asks, and they are not the same one:
///
/// * `Applied` — what did the policy do (`blocked`, `replaced`, …);
/// * `Waived` — what would it have done where it did nothing. That is the
///   `observe` case, so the condition also requires `action = 'allowed'`:
///   without it, a real block (configured `block`, applied `blocked`) would
///   answer "would block", which is exactly backwards.
#[derive(Debug, Clone)]
pub enum ActionFilter {
    /// One or more values of the `action` column.
    Applied(Vec<String>),
    /// One or more values of `configured_action`, with `action = 'allowed'`.
    Waived(Vec<String>),
}

/// The filters the incident list and the export share.
///
/// Every value arrives as a bound parameter; the type carries nothing that can
/// become SQL text, which is the rule that keeps a filter from being an
/// injection point.
#[derive(Debug, Clone, Default)]
pub struct IncidentFilter {
    /// One sandbox, or every sandbox of the environment when `None`.
    pub sandbox_id: Option<Uuid>,
    /// One detector's name.
    pub detector: Option<String>,
    /// An action value and the column it belongs to.
    pub action: Option<ActionFilter>,
    /// `filter`, `document` or `ai_rescan`.
    pub source: Option<String>,
    /// Only this time and newer.
    pub from: Option<DateTime<Utc>>,
    /// Only this time and older.
    pub to: Option<DateTime<Utc>>,
}

/// One incident to write: a masked excerpt, a fingerprint, and what happened.
///
/// No field carries the value, which is the point: the type cannot express a
/// write of the content even if a caller wanted one.
pub struct NewIncident<'a> {
    /// The sandbox the content belongs to; the incident row requires one.
    pub sandbox_id: Uuid,
    /// What fired.
    pub detector: Detector,
    /// What the policy did.
    pub action: IncidentAction,
    /// What the policy asked for, when it differs from what happened.
    pub configured_action: &'a str,
    /// `info`, `warning` or `critical`; derived from the action by the service.
    pub severity: &'a str,
    /// First and last characters of the value, stars between.
    pub masked_value: &'a str,
    /// SHA-256 of the value, lowercase hex.
    pub value_fingerprint: &'a str,
    /// What took the value's place in the rewritten text.
    pub replacement: Option<&'a str>,
    /// Where the content was going, when the caller named a destination.
    pub destination: Option<&'a str>,
    /// `outbound` or `inbound`.
    pub direction: &'a str,
    /// Whether the content counted as a delivery to a cloud destination.
    pub cloud_delivery: bool,
    /// The proxy's request id.
    pub request_id: Option<&'a str>,
    /// The conversation or session the content belonged to.
    pub conversation: Option<&'a str>,
    /// `filter`, `document` or `ai_rescan`.
    pub source: &'a str,
}

/// Whether a sandbox exists in this environment.
///
/// It lives here rather than in `sandboxes.rs` for the same reason the ingest
/// node lookup lives in `telemetry.rs`: it exists only for this write path,
/// which must know that the sandbox it is about to write an incident for is real
/// before it writes one. Reading the whole sandbox row (its joins, its spec)
/// would make a per-message inspection pay for a screen it never shows.
pub async fn sandbox_exists(
    scope: &mut TenantScope<'_>,
    sandbox_id: Uuid,
) -> Result<bool, StoreError> {
    let found: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM sandboxes WHERE environment_id = $1 AND id = $2",
    )
    .bind(scope.environment_id())
    .bind(sandbox_id)
    .fetch_optional(scope.connection())
    .await?;
    Ok(found.is_some())
}

/// The settings row for one scope, or `None` when nothing was saved.
///
/// `sandbox_id: None` reads the environment default row. The comparison is
/// `IS NOT DISTINCT FROM` because the default row's key *is* NULL, and `= NULL`
/// matches nothing — the classic reason a "default" configuration silently never
/// applies.
pub async fn settings_for(
    scope: &mut TenantScope<'_>,
    sandbox_id: Option<Uuid>,
) -> Result<Option<PrivacySettings>, StoreError> {
    let statement = format!(
        "SELECT {SETTINGS_COLUMNS} FROM privacy_settings \
          WHERE environment_id = $1 AND sandbox_id IS NOT DISTINCT FROM $2"
    );
    let row = sqlx::query(&statement)
        .bind(scope.environment_id())
        .bind(sandbox_id)
        .fetch_optional(scope.connection())
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };

    let mode: String = row.try_get("mode")?;
    let mode = PrivacyMode::parse(&mode)
        .ok_or_else(|| StoreError::UnexpectedData(format!("unknown privacy mode: {mode}")))?;

    let names: Vec<String> = row.try_get("detectors")?;
    let mut detectors = Vec::with_capacity(names.len());
    for name in names {
        let detector = Detector::parse(&name)
            .ok_or_else(|| StoreError::UnexpectedData(format!("unknown detector: {name}")))?;
        detectors.push(detector);
    }

    let actions: serde_json::Value = row.try_get("actions")?;
    let actions: BTreeMap<Detector, Action> = serde_json::from_value(actions)
        .map_err(|error| StoreError::UnexpectedData(format!("privacy actions: {error}")))?;

    let updated_at: DateTime<Utc> = row.try_get("updated_at")?;

    Ok(Some(PrivacySettings {
        sandbox_id: row.try_get("sandbox_id")?,
        mode,
        detectors,
        actions,
        block_cloud_egress: row.try_get("block_cloud_egress")?,
        retention_days: row.try_get("retention_days")?,
        allow_reveal: row.try_get("allow_reveal")?,
        keep_chats: row.try_get("keep_chats")?,
        chat_retention_days: row.try_get("chat_retention_days")?,
        fail_closed: row.try_get("fail_closed")?,
        max_inspect_bytes: row.try_get("max_inspect_bytes")?,
        updated_by: row.try_get("updated_by")?,
        updated_at: Some(updated_at),
    }))
}

/// Write the settings row for its scope, replacing what was there.
///
/// The conflict target is the named constraint because the default row's key
/// contains a NULL, and PostgreSQL's inference for a nullable key is only
/// reliable through the constraint name. Two concurrent saves therefore collide
/// on the constraint instead of producing two "defaults".
pub async fn save_settings(
    scope: &mut TenantScope<'_>,
    settings: &PrivacySettings,
) -> Result<(), StoreError> {
    let detectors: Vec<String> = settings
        .detectors
        .iter()
        .map(|detector| detector.as_str().to_string())
        .collect();
    let actions = serde_json::to_value(&settings.actions)
        .map_err(|error| StoreError::UnexpectedData(format!("privacy actions: {error}")))?;

    sqlx::query(
        "INSERT INTO privacy_settings (environment_id, sandbox_id, mode, detectors, actions, \
            block_cloud_egress, retention_days, allow_reveal, keep_chats, chat_retention_days, \
            fail_closed, max_inspect_bytes, updated_by, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, now()) \
         ON CONFLICT ON CONSTRAINT privacy_settings_scope DO UPDATE SET \
            mode = EXCLUDED.mode, \
            detectors = EXCLUDED.detectors, \
            actions = EXCLUDED.actions, \
            block_cloud_egress = EXCLUDED.block_cloud_egress, \
            retention_days = EXCLUDED.retention_days, \
            allow_reveal = EXCLUDED.allow_reveal, \
            keep_chats = EXCLUDED.keep_chats, \
            chat_retention_days = EXCLUDED.chat_retention_days, \
            fail_closed = EXCLUDED.fail_closed, \
            max_inspect_bytes = EXCLUDED.max_inspect_bytes, \
            updated_by = EXCLUDED.updated_by, \
            updated_at = now()",
    )
    .bind(scope.environment_id())
    .bind(settings.sandbox_id)
    .bind(settings.mode.as_str())
    .bind(&detectors)
    .bind(&actions)
    .bind(settings.block_cloud_egress)
    .bind(settings.retention_days)
    .bind(settings.allow_reveal)
    .bind(settings.keep_chats)
    .bind(settings.chat_retention_days)
    .bind(settings.fail_closed)
    .bind(settings.max_inspect_bytes)
    .bind(settings.updated_by)
    .execute(scope.connection())
    .await?;
    Ok(())
}

/// Remove a sandbox's override so it inherits the environment default again.
///
/// Returns whether a row was removed: "inherit again" on a sandbox that had no
/// override is not an error, but the caller can tell the two apart for the audit
/// trail.
pub async fn delete_override(
    scope: &mut TenantScope<'_>,
    sandbox_id: Uuid,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "DELETE FROM privacy_settings WHERE environment_id = $1 AND sandbox_id = $2",
    )
    .bind(scope.environment_id())
    .bind(sandbox_id)
    .execute(scope.connection())
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Write one incident and return its id.
///
/// The row is evidence, so it is insert-only: there is no update or delete
/// statement for an incident except the retention sweep, which removes whole
/// days rather than rewriting one record.
///
/// The node is copied from the sandbox in the same statement, so the row says
/// where the traffic came from even after the sandbox moved — and an inspection
/// per message does not pay for a second round trip to learn it.
pub async fn insert_incident(
    scope: &mut TenantScope<'_>,
    incident: NewIncident<'_>,
) -> Result<Uuid, StoreError> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO privacy_incidents (environment_id, sandbox_id, detector, action, \
            configured_action, severity, masked_value, value_fingerprint, replacement, \
            destination, direction, cloud_delivery, request_id, conversation, node_id, source) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, \
            (SELECT node_id FROM sandboxes WHERE environment_id = $1 AND id = $2), $15) \
         RETURNING id",
    )
    .bind(scope.environment_id())
    .bind(incident.sandbox_id)
    .bind(incident.detector.as_str())
    .bind(incident.action.as_str())
    .bind(incident.configured_action)
    .bind(incident.severity)
    .bind(incident.masked_value)
    .bind(incident.value_fingerprint)
    .bind(incident.replacement)
    .bind(incident.destination)
    .bind(incident.direction)
    .bind(incident.cloud_delivery)
    .bind(incident.request_id)
    .bind(incident.conversation)
    .bind(incident.source)
    .fetch_one(scope.connection())
    .await?;
    Ok(id)
}

/// The incidents that match one filter, newest first.
///
/// Keyset paging on `(created_at, id)`: a cursor is the last row of the previous
/// page, so a page never shifts under a concurrent insert. `limit` is bound and
/// the caller clamps it.
pub async fn list_incidents(
    scope: &mut TenantScope<'_>,
    filter: &IncidentFilter,
    cursor: Option<(DateTime<Utc>, Uuid)>,
    limit: i64,
) -> Result<Vec<PrivacyIncident>, StoreError> {
    let mut statement = String::from(INCIDENT_SELECT);
    let mut conditions: Vec<String> = vec!["i.environment_id = $1".to_string()];
    // The number of placeholders named so far, kept beside the conditions
    // because a condition can name more than one (`(a, b) < ($n, $n+1)`).
    let mut binds = 1usize;
    if filter.sandbox_id.is_some() {
        binds += 1;
        conditions.push(format!("i.sandbox_id = ${binds}"));
    }
    if filter.detector.is_some() {
        binds += 1;
        conditions.push(format!("i.detector = ${binds}"));
    }
    match &filter.action {
        Some(ActionFilter::Applied(_)) => {
            binds += 1;
            conditions.push(format!("i.action = ANY(${binds})"));
        }
        Some(ActionFilter::Waived(_)) => {
            binds += 1;
            conditions.push(format!(
                "i.configured_action = ANY(${binds}) AND i.action = 'allowed'"
            ));
        }
        None => {}
    }
    if filter.source.is_some() {
        binds += 1;
        conditions.push(format!("i.source = ${binds}"));
    }
    if filter.from.is_some() {
        binds += 1;
        conditions.push(format!("i.created_at >= ${binds}"));
    }
    if filter.to.is_some() {
        binds += 1;
        conditions.push(format!("i.created_at <= ${binds}"));
    }
    if cursor.is_some() {
        binds += 2;
        // The casts make the parameter types explicit: a row comparison against
        // two placeholders is otherwise a question PostgreSQL answers by
        // guessing, and a guess that fails is a 500 on every page 2.
        conditions.push(format!(
            "(i.created_at, i.id) < (${}::timestamptz, ${binds}::uuid)",
            binds - 1
        ));
    }
    statement.push_str(" WHERE ");
    statement.push_str(&conditions.join(" AND "));
    statement.push_str(&format!(
        " ORDER BY i.created_at DESC, i.id DESC LIMIT ${}",
        binds + 1
    ));

    let mut query = sqlx::query(&statement).bind(scope.environment_id());
    if let Some(sandbox_id) = filter.sandbox_id {
        query = query.bind(sandbox_id);
    }
    if let Some(detector) = &filter.detector {
        query = query.bind(detector);
    }
    if let Some(action) = &filter.action {
        let values = match action {
            ActionFilter::Applied(values) | ActionFilter::Waived(values) => values.clone(),
        };
        query = query.bind(values);
    }
    if let Some(source) = &filter.source {
        query = query.bind(source);
    }
    if let Some(from) = filter.from {
        query = query.bind(from);
    }
    if let Some(to) = filter.to {
        query = query.bind(to);
    }
    if let Some((created_at, id)) = cursor {
        query = query.bind(created_at).bind(id);
    }
    let rows = query.bind(limit).fetch_all(scope.connection()).await?;

    let mut incidents = Vec::with_capacity(rows.len());
    for row in rows {
        incidents.push(incident_from_row(&row)?);
    }
    Ok(incidents)
}

/// Map one joined row to its incident.
fn incident_from_row(row: &sqlx::postgres::PgRow) -> Result<PrivacyIncident, StoreError> {
    let detector: String = row.try_get("detector")?;
    let detector = Detector::parse(&detector)
        .ok_or_else(|| StoreError::UnexpectedData(format!("unknown detector: {detector}")))?;
    let action: String = row.try_get("action")?;
    let action = IncidentAction::parse(&action)
        .ok_or_else(|| StoreError::UnexpectedData(format!("unknown incident action: {action}")))?;
    Ok(PrivacyIncident {
        id: row.try_get("id")?,
        environment_id: row.try_get("environment_id")?,
        sandbox_id: row.try_get("sandbox_id")?,
        sandbox_name: row.try_get("sandbox_name")?,
        detector,
        action,
        configured_action: row.try_get("configured_action")?,
        severity: row.try_get("severity")?,
        masked_value: row.try_get("masked_value")?,
        value_fingerprint: row.try_get("value_fingerprint")?,
        replacement: row.try_get("replacement")?,
        destination: row.try_get("destination")?,
        direction: row.try_get("direction")?,
        cloud_delivery: row.try_get("cloud_delivery")?,
        request_id: row.try_get("request_id")?,
        conversation: row.try_get("conversation")?,
        node_id: row.try_get("node_id")?,
        source: row.try_get("source")?,
        revealable: row.try_get("revealable")?,
        created_at: row.try_get("created_at")?,
    })
}

/// The counters one summary reports, and the moment of the newest incident.
#[derive(Debug, Clone, Default)]
pub struct SummaryCounts {
    /// Incidents the policy refused.
    pub blocked: i64,
    /// Incidents whose value was rewritten.
    pub replaced: i64,
    /// Incidents whose value was masked in place.
    pub redacted: i64,
    /// Incidents that were recorded and let through unchanged.
    pub forwarded: i64,
    /// `observe` findings the policy would have blocked.
    pub would_block: i64,
    /// `observe` findings the policy would have rewritten.
    pub would_replace: i64,
    /// The newest incident's time; `None` when nothing matched.
    pub last_at: Option<DateTime<Utc>>,
    /// One count per detector, largest first.
    pub by_detector: Vec<(String, i64)>,
}

/// The counts of one scope, in two statements because they aggregate differently.
///
/// `FILTER` rather than five round trips: the counts belong to one scan of the
/// same window, and a report that issued one query per counter would disagree
/// with itself the moment a request landed between them.
pub async fn summary(
    scope: &mut TenantScope<'_>,
    sandbox_id: Option<Uuid>,
    from: Option<DateTime<Utc>>,
) -> Result<SummaryCounts, StoreError> {
    let row = sqlx::query(
        "SELECT \
            count(*) FILTER (WHERE i.action = 'blocked') AS blocked, \
            count(*) FILTER (WHERE i.action = 'replaced') AS replaced, \
            count(*) FILTER (WHERE i.action = 'redacted') AS redacted, \
            count(*) FILTER (WHERE i.action = 'allowed') AS forwarded, \
            count(*) FILTER (WHERE i.action = 'allowed' AND i.configured_action = 'block') \
                AS would_block, \
            count(*) FILTER (WHERE i.action = 'allowed' \
                AND i.configured_action IN ('replace', 'redact')) AS would_replace, \
            max(i.created_at) AS last_at \
         FROM privacy_incidents i \
          WHERE i.environment_id = $1 \
            AND ($2::uuid IS NULL OR i.sandbox_id = $2) \
            AND ($3::timestamptz IS NULL OR i.created_at >= $3)",
    )
    .bind(scope.environment_id())
    .bind(sandbox_id)
    .bind(from)
    .fetch_one(scope.connection())
    .await?;

    let detectors = sqlx::query(
        "SELECT i.detector, count(*) AS n FROM privacy_incidents i \
          WHERE i.environment_id = $1 \
            AND ($2::uuid IS NULL OR i.sandbox_id = $2) \
            AND ($3::timestamptz IS NULL OR i.created_at >= $3) \
          GROUP BY i.detector ORDER BY count(*) DESC, i.detector",
    )
    .bind(scope.environment_id())
    .bind(sandbox_id)
    .bind(from)
    .fetch_all(scope.connection())
    .await?;

    let mut by_detector = Vec::with_capacity(detectors.len());
    for detector in detectors {
        by_detector.push((detector.try_get("detector")?, detector.try_get("n")?));
    }

    Ok(SummaryCounts {
        blocked: row.try_get("blocked")?,
        replaced: row.try_get("replaced")?,
        redacted: row.try_get("redacted")?,
        forwarded: row.try_get("forwarded")?,
        would_block: row.try_get("would_block")?,
        would_replace: row.try_get("would_replace")?,
        last_at: row.try_get("last_at")?,
        by_detector,
    })
}

/// Delete this environment's incidents older than `cutoff` and report how many.
///
/// Retention, not a user delete: the caller passes the moment the window
/// started, derived from `retention_days`. A purge that a second request repeats
/// removes nothing the second time, so it is safe to run on a schedule.
pub async fn purge_before(
    scope: &mut TenantScope<'_>,
    cutoff: DateTime<Utc>,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "DELETE FROM privacy_incidents WHERE environment_id = $1 AND created_at < $2",
    )
    .bind(scope.environment_id())
    .bind(cutoff)
    .execute(scope.connection())
    .await?;
    Ok(result.rows_affected())
}

/// Delete every incident older than its own scope's retention window.
///
/// One statement instead of a loop per sandbox: the window is chosen by
/// `COALESCE(sandbox row, environment row, $2)` inside the `DELETE`, so a
/// sandbox with its own `retention_days` is swept at its own pace and the
/// environment default applies to every other one. `$2` is the organisation
/// baseline the caller resolved, or the code default when there is none.
pub async fn purge_by_policy(
    scope: &mut TenantScope<'_>,
    fallback_days: i32,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "DELETE FROM privacy_incidents AS victim \
          WHERE victim.environment_id = $1 \
            AND victim.created_at < now() - make_interval(days => COALESCE( \
                (SELECT scope.retention_days FROM privacy_settings scope \
                  WHERE scope.environment_id = victim.environment_id \
                    AND scope.sandbox_id = victim.sandbox_id), \
                (SELECT scope.retention_days FROM privacy_settings scope \
                  WHERE scope.environment_id = victim.environment_id \
                    AND scope.sandbox_id IS NULL), \
                $2))",
    )
    .bind(scope.environment_id())
    .bind(fallback_days)
    .execute(scope.connection())
    .await?;
    Ok(result.rows_affected())
}
