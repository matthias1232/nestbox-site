//! Exempt one found value by its fingerprint (ADR 0062).
//!
//! An operator (for the whole environment) or a sandbox's owner (for that
//! sandbox) can allow a pair — a detector and the SHA-256 of the value — for a time
//! or permanently, so a re-upload of the same content passes instead of being
//! blocked again. The entry never holds the value: a fingerprint is what a later
//! inspection computes again, and a row cannot be turned back into the secret it
//! came from.
//!
//! Three rules shape this file.
//!
//! 1. An environment-wide entry changes what every sandbox may send, so it is
//!    `PolicyWrite`. An entry scoped to one sandbox is that sandbox's policy, so
//!    its owner's `SandboxPolicy` is enough — the same split `policy_service`
//!    makes for rules.
//! 2. A detector that finds a credential or an identifier is allowlisted only by
//!    an admin. Hiding a leaked key from every later inspection is not a
//!    convenience, it is the failure the product exists to prevent.
//! 3. The allowlist is a control change, so it is audited and published on the
//!    live feed; the console then refreshes the traffic and privacy views without
//!    a reload.

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use uuid::Uuid;

use super::{require, ServiceContext};
use crate::domain::auth::{Permission, Principal, Role};
use crate::domain::telemetry::LiveEvent;
use crate::error::{ApiError, ErrorCode};
use crate::store::postgres::privacy_allowlist as store;
use crate::store::TenantScope;

/// The detectors whose match is a secret or a personal identifier.
///
/// Exempting one hides a leak from every later inspection, so the rule is that
/// only an administrator may do it. The spellings are the database's, not the
/// Rust enum's, because a row may be older than the enum variant.
const SECRET_DETECTORS: [&str; 5] = [
    "credentials",
    "api_keys",
    "credit_cards",
    "iban",
    "national_ids",
];

/// Every detector spelling the schema accepts (`privacy_settings.detectors`).
///
/// Validated here rather than left to the `CHECK` constraint, so an unknown
/// detector is a 422 that names the field instead of a 500 from a constraint
/// violation.
const KNOWN_DETECTORS: [&str; 11] = [
    "credentials",
    "api_keys",
    "email_addresses",
    "person_names",
    "ip_addresses",
    "hostnames",
    "phone_numbers",
    "iban",
    "credit_cards",
    "financial_data",
    "national_ids",
];

/// Shortest reason the schema accepts.
const REASON_MIN: usize = 3;

/// Longest reason the schema accepts.
const REASON_MAX: usize = 500;

/// Longest destination we accept: enough for a host, a path and a query.
const DESTINATION_MAX: usize = 300;

/// The longest an incident can be allowed from the console: one year.
const MAX_MINUTES: i32 = 365 * 24 * 60;

/// The body of a new allowlist entry.
#[derive(Debug, Deserialize)]
pub struct AllowRequest {
    /// This sandbox, or the whole environment when omitted.
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
    /// Which detector the value was found by.
    pub detector: String,
    /// SHA-256 of the value; the value itself is never sent.
    pub value_fingerprint: String,
    /// Narrow the entry to one destination, when the caller wants that.
    #[serde(default)]
    pub destination: Option<String>,
    /// Why it is allowed.
    pub reason: String,
    /// When the entry stops applying; omitted means for good.
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

/// The active (detector, fingerprint) pairs one sandbox inherits.
///
/// Called by the inspection path with a system scope, not a user's, because the
/// accounting proxy asks on a sandbox's behalf and carries no session. The
/// environment comes from the caller (resolved from the sandbox), never from the
/// request body.
pub async fn allowed(
    ctx: &ServiceContext,
    environment_id: Uuid,
    sandbox_id: Option<Uuid>,
) -> Result<HashSet<(String, String)>, ApiError> {
    let mut scope = TenantScope::begin(&ctx.pool, environment_id)
        .await
        .map_err(ApiError::from)?;
    let pairs = store::active_pairs(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(pairs.into_iter().collect())
}

/// The entries that apply to one sandbox, or every entry of the environment.
pub async fn list(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Option<Uuid>,
) -> Result<serde_json::Value, ApiError> {
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    // The check comes first so a caller without the permission learns that and
    // not whether the sandbox exists.
    crate::services::policy_service::require_sandbox_scope(&mut scope, principal, sandbox_id)
        .await?;
    let entries = store::list(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(serde_json::json!({
        "items": entries.iter().map(entry_json).collect::<Vec<_>>(),
    }))
}

/// Add an entry.
///
/// The validation order matters: permission, then shape, then the secret rule,
/// then the write. A caller who is not allowed to write learns nothing about the
/// body, and a member who tries to allow a credential is refused before the row
/// exists rather than after it is rejected by a constraint.
pub async fn create(
    ctx: &ServiceContext,
    principal: &Principal,
    request: AllowRequest,
) -> Result<serde_json::Value, ApiError> {
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    crate::services::policy_service::require_sandbox_scope(
        &mut scope,
        principal,
        request.sandbox_id,
    )
    .await?;
    if let Some(sandbox_id) = request.sandbox_id {
        // Also for an operator or an admin: a foreign key violation would be a
        // 500, and a sandbox id from another tenant is a body mistake.
        crate::store::postgres::sandboxes::get(&mut scope, sandbox_id)
            .await
            .map_err(ApiError::from)?;
    }
    let detector = validate_detector(&request.detector)?;
    validate_fingerprint(&request.value_fingerprint)?;
    let reason = validate_reason(&request.reason)?;
    require_not_secret(principal, &detector)?;
    let destination = validate_destination(request.destination.as_deref())?;
    let expires_at = validate_expiry(request.expires_at)?;

    let created = store::insert(
        &mut scope,
        store::NewAllowlistEntry {
            sandbox_id: request.sandbox_id,
            detector: &detector,
            value_fingerprint: &request.value_fingerprint,
            destination: destination.as_deref(),
            reason: &reason,
            expires_at,
            created_by: Some(principal.user_id),
        },
    )
    .await
    .map_err(ApiError::from)?;
    audit(
        &mut scope,
        principal,
        "privacy.allow",
        &created,
        serde_json::json!({ "source": "manual" }),
    )
    .await?;
    scope.commit().await.map_err(ApiError::from)?;
    publish(ctx, &created);
    Ok(entry_json(&created))
}

/// Remove an entry.
///
/// The row decides the permission, so the entry is read first: deleting an
/// environment-wide exemption is `PolicyWrite`, deleting one sandbox's is its
/// owner's call.
pub async fn remove(ctx: &ServiceContext, principal: &Principal, id: Uuid) -> Result<(), ApiError> {
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let entry = store::find(&mut scope, id)
        .await
        .map_err(ApiError::from)?
        .ok_or_else(|| {
            ApiError::not_found(ErrorCode::NOT_FOUND, "No such allowlist entry.")
        })?;
    crate::services::policy_service::require_sandbox_scope(&mut scope, principal, entry.sandbox_id)
        .await?;
    if !store::delete(&mut scope, id).await.map_err(ApiError::from)? {
        return Err(ApiError::not_found(
            ErrorCode::NOT_FOUND,
            "No such allowlist entry.",
        ));
    }
    audit(
        &mut scope,
        principal,
        "privacy.allow_remove",
        &entry,
        serde_json::json!({}),
    )
    .await?;
    scope.commit().await.map_err(ApiError::from)?;
    publish(ctx, &entry);
    Ok(())
}

/// Allow the value of one incident, for its sandbox or for the whole environment.
///
/// This is the one-click path from the incident list: the fingerprint and the
/// detector come from the stored incident, so the console never has to know the
/// value. `minutes` bounds the entry in time, which is the version an operator
/// chooses when the content is legitimate today but should not stay allowed
/// forever.
pub async fn allow_incident(
    ctx: &ServiceContext,
    principal: &Principal,
    incident_id: Uuid,
    scope_name: &str,
    minutes: Option<i32>,
) -> Result<serde_json::Value, ApiError> {
    let sandbox_scoped = match scope_name {
        "sandbox" => true,
        "environment" => false,
        _ => {
            return Err(ApiError::validation(
                "An allow is scoped to 'sandbox' or 'environment'.",
            ))
        }
    };
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let incident = store::incident(&mut scope, incident_id)
        .await
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::not_found(ErrorCode::NOT_FOUND, "No such incident."))?;
    if sandbox_scoped {
        crate::services::policy_service::require_sandbox_scope(
            &mut scope,
            principal,
            Some(incident.sandbox_id),
        )
        .await?;
    } else {
        require(principal, Permission::PolicyWrite)?;
    }
    let Some(fingerprint) = incident.value_fingerprint.clone() else {
        return Err(ApiError::validation(
            "This incident has no value fingerprint, so it cannot be allowlisted.",
        ));
    };
    validate_fingerprint(&fingerprint)?;
    require_not_secret(principal, &incident.detector)?;
    let expires_at = expiry_after_minutes(minutes)?;
    let reason = format!("Allowed from incident {}", short_id(incident.id));
    let created = store::insert(
        &mut scope,
        store::NewAllowlistEntry {
            sandbox_id: sandbox_scoped.then_some(incident.sandbox_id),
            detector: &incident.detector,
            value_fingerprint: &fingerprint,
            destination: incident.destination.as_deref(),
            reason: &reason,
            expires_at,
            created_by: Some(principal.user_id),
        },
    )
    .await
    .map_err(ApiError::from)?;
    audit(
        &mut scope,
        principal,
        "privacy.allow",
        &created,
        serde_json::json!({
            "source": "incident",
            "incident_id": incident.id,
        }),
    )
    .await?;
    scope.commit().await.map_err(ApiError::from)?;
    publish(ctx, &created);
    Ok(entry_json(&created))
}

/// Record who allowed what, so the exemption has an owner.
///
/// The fingerprint is not written to the audit row: a hash is not a secret, but
/// the audit trail is read by more people than the incident list, and the
/// detector plus the scope is enough to explain the change.
async fn audit(
    scope: &mut TenantScope<'_>,
    principal: &Principal,
    kind: &str,
    entry: &store::AllowlistEntry,
    detail: serde_json::Value,
) -> Result<(), ApiError> {
    let mut detail = detail;
    if let Some(object) = detail.as_object_mut() {
        object.insert(
            "detector".to_string(),
            serde_json::Value::String(entry.detector.clone()),
        );
        object.insert(
            "sandbox_id".to_string(),
            serde_json::to_value(entry.sandbox_id).unwrap_or(serde_json::Value::Null),
        );
        object.insert(
            "expires_at".to_string(),
            serde_json::to_value(entry.expires_at).unwrap_or(serde_json::Value::Null),
        );
    }
    crate::store::postgres::audit::record(
        scope,
        crate::store::postgres::audit::NewAuditEvent {
            actor_id: Some(principal.user_id),
            actor_label: &principal.display_name,
            kind,
            subject_type: Some("privacy_allowlist"),
            subject_id: Some(entry.id),
            detail: &detail,
            request_id: None,
        },
    )
    .await
    .map_err(ApiError::from)
}

/// Tell the console that a privacy decision changed.
///
/// Published after the commit, so a subscriber that reacts by reading the
/// allowlist sees the new row. An environment-wide entry names no sandbox, which
/// is what the event's `Option<Uuid>` is for.
fn publish(ctx: &ServiceContext, entry: &store::AllowlistEntry) {
    ctx.bus.publish(LiveEvent::SandboxControlChanged {
        sandbox_id: entry.sandbox_id,
        environment_id: entry.environment_id,
        what: "privacy".to_string(),
        detail: serde_json::json!({
            "allowlist_id": entry.id,
            "detector": entry.detector,
            "scope": if entry.sandbox_id.is_some() { "sandbox" } else { "environment" },
        }),
    });
}

/// One entry as the API returns it.
fn entry_json(entry: &store::AllowlistEntry) -> serde_json::Value {
    serde_json::json!({
        "id": entry.id,
        "sandbox_id": entry.sandbox_id,
        "detector": entry.detector,
        "value_fingerprint": entry.value_fingerprint,
        "destination": entry.destination,
        "reason": entry.reason,
        "expires_at": entry.expires_at,
        "created_by": entry.created_by,
        "created_at": entry.created_at,
    })
}

/// The first eight characters of an id, for a reason a person can match.
fn short_id(id: Uuid) -> String {
    id.to_string().chars().take(8).collect()
}

/// The detector spelling, lower-cased and checked against the schema's list.
fn validate_detector(detector: &str) -> Result<String, ApiError> {
    let normalized = detector.trim().to_lowercase();
    if KNOWN_DETECTORS.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(ApiError::validation(format!(
            "Unknown detector '{normalized}'. Known detectors: {}.",
            KNOWN_DETECTORS.join(", ")
        )))
    }
}

/// A fingerprint is the lowercase SHA-256 hex digest the inspection path writes.
///
/// Checked here so a truncated or upper-case hash does not become a row that
/// silently never matches.
fn validate_fingerprint(fingerprint: &str) -> Result<(), ApiError> {
    let ok = fingerprint.len() == 64
        && fingerprint
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    if ok {
        Ok(())
    } else {
        Err(ApiError::validation(
            "value_fingerprint must be a lowercase SHA-256 hex digest (64 characters).",
        ))
    }
}

/// A reason is 3 to 500 characters, counted the way the schema counts them.
fn validate_reason(reason: &str) -> Result<String, ApiError> {
    let trimmed = reason.trim();
    let length = trimmed.chars().count();
    if length < REASON_MIN || length > REASON_MAX {
        return Err(ApiError::validation(format!(
            "reason must be between {REASON_MIN} and {REASON_MAX} characters."
        )));
    }
    Ok(trimmed.to_string())
}

/// Refuse a credential or identifier exemption to everybody but an admin.
fn require_not_secret(principal: &Principal, detector: &str) -> Result<(), ApiError> {
    if is_secret_detector(detector) && principal.role != Role::Admin {
        return Err(ApiError::refused(
            "Only an administrator may allowlist a detector that finds secrets or identifiers.",
        ));
    }
    Ok(())
}

/// Whether this detector's match is a secret or a personal identifier.
fn is_secret_detector(detector: &str) -> bool {
    SECRET_DETECTORS.contains(&detector)
}

/// An empty destination is no destination, and a long one is a mistake.
fn validate_destination(destination: Option<&str>) -> Result<Option<String>, ApiError> {
    match destination.map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) if value.chars().count() > DESTINATION_MAX => Err(ApiError::validation(format!(
            "destination must be at most {DESTINATION_MAX} characters."
        ))),
        Some(value) => Ok(Some(value.to_string())),
    }
}

/// An explicit expiry must be in the future; a past one would be a dead entry.
fn validate_expiry(expires_at: Option<DateTime<Utc>>) -> Result<Option<DateTime<Utc>>, ApiError> {
    match expires_at {
        Some(moment) if moment <= Utc::now() => Err(ApiError::validation(
            "expires_at must be in the future.",
        )),
        other => Ok(other),
    }
}

/// The expiry of an incident allow, from a number of minutes.
///
/// `None` means permanent; the range exists so a typo (`5256000`) does not become
/// an exemption that outlives the review it came from.
fn expiry_after_minutes(minutes: Option<i32>) -> Result<Option<DateTime<Utc>>, ApiError> {
    match minutes {
        None => Ok(None),
        Some(value) if (1..=MAX_MINUTES).contains(&value) => {
            Ok(Some(Utc::now() + Duration::minutes(i64::from(value))))
        }
        Some(_) => Err(ApiError::validation(format!(
            "minutes must be between 1 and {MAX_MINUTES} (one year)."
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lowercase_sha256_is_the_only_accepted_fingerprint() {
        assert!(validate_fingerprint(&"a".repeat(64)).is_ok());
        assert!(validate_fingerprint(&"A".repeat(64)).is_err());
        assert!(validate_fingerprint(&"a".repeat(63)).is_err());
        assert!(validate_fingerprint("not a hash").is_err());
    }

    #[test]
    fn a_reason_shorter_than_three_characters_is_refused() {
        assert!(validate_reason("ok").is_err());
        assert!(validate_reason("  ok  ").is_err());
        assert_eq!(validate_reason(" because ").unwrap_or_default(), "because");
        assert!(validate_reason(&"x".repeat(501)).is_err());
    }

    #[test]
    fn an_unknown_detector_is_refused_and_a_known_one_is_normalised() {
        assert_eq!(validate_detector(" Email_Addresses ").unwrap_or_default(), "email_addresses");
        assert!(validate_detector("passwords").is_err());
        // The database knows this one even while the Rust enum may not.
        assert_eq!(validate_detector("national_ids").unwrap_or_default(), "national_ids");
    }

    #[test]
    fn the_secret_detectors_are_the_ones_only_an_admin_may_allow() {
        for detector in ["credentials", "api_keys", "credit_cards", "iban", "national_ids"] {
            assert!(is_secret_detector(detector), "{detector} should be a secret");
        }
        for detector in ["email_addresses", "person_names", "hostnames", "financial_data"] {
            assert!(!is_secret_detector(detector), "{detector} should be allowable");
        }
    }

    #[test]
    fn an_empty_destination_is_no_destination() {
        assert_eq!(validate_destination(Some("   ")).unwrap_or(Some("x".into())), None);
        assert_eq!(
            validate_destination(Some(" api.example.com")).unwrap_or(None),
            Some("api.example.com".to_string())
        );
    }

    #[test]
    fn an_expiry_must_be_in_the_future() {
        assert!(validate_expiry(Some(Utc::now() - Duration::minutes(1))).is_err());
        assert!(validate_expiry(Some(Utc::now() + Duration::minutes(5))).is_ok());
        assert!(validate_expiry(None).is_ok());
    }

    #[test]
    fn minutes_bound_a_temporary_allow_and_are_capped_at_a_year() {
        assert!(expiry_after_minutes(None).unwrap_or(Some(Utc::now())).is_none());
        assert!(expiry_after_minutes(Some(60)).unwrap_or(None).is_some());
        assert!(expiry_after_minutes(Some(0)).is_err());
        assert!(expiry_after_minutes(Some(MAX_MINUTES + 1)).is_err());
    }

    #[test]
    fn a_short_id_is_eight_characters_of_the_uuid() {
        let id = Uuid::parse_str("12345678-90ab-cdef-1234-567890abcdef").unwrap_or(Uuid::nil());
        assert_eq!(short_id(id), "12345678");
    }
}
