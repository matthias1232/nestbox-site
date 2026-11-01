//! Incident export (CSV or JSON) and the summary of one sandbox or the
//! environment (package P01).
//!
//! The export is a copy of the environment's evidence leaving the appliance, so
//! two rules are structural here rather than polite:
//!
//! * **never the plaintext** — the columns are the incident row's own, and the
//!   row has no column for the value (see `0056_privacy_layer.sql`);
//! * **one query** — the export and the list share the store's filter, so a
//!   download cannot disagree with the screen it was taken from.
//!
//! The summary counts what happened and what the policy would have done, which
//! is the pair that makes `observe` usable: a count of "allowed" alone cannot
//! tell "nothing was found" from "a block was waived".

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::privacy_service::{self, IncidentQuery};
use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// The two download shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// A spreadsheet: one header row, one row per incident.
    Csv,
    /// The API's own shape, for a script that already speaks JSON.
    Json,
}

impl ExportFormat {
    /// Read the wire spelling; unknown input is `None`, never a silent default.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "csv" | "" => Some(Self::Csv),
            "json" => Some(Self::Json),
            _ => None,
        }
    }

    /// The content type of the download.
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Csv => "text/csv; charset=utf-8",
            Self::Json => "application/json; charset=utf-8",
        }
    }

    /// The file-name suffix, so a browser saves `incidents-….csv`.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }
}

/// The CSV columns, in the order a reader sees them.
///
/// One list, used for the header and for every row, so a column cannot be added
/// to one and forgotten in the other. `masked_value` and `replacement` are the
/// only two traces of the content: the value itself is not in the row at all.
const CSV_COLUMNS: [&str; 17] = [
    "id",
    "created_at",
    "sandbox_id",
    "sandbox_name",
    "detector",
    "action",
    "configured_action",
    "severity",
    "direction",
    "source",
    "destination",
    "cloud_delivery",
    "request_id",
    "conversation",
    "node_id",
    "masked_value",
    "replacement",
];

/// One field as CSV sees it.
///
/// Quoted when it contains a separator, a quote or a line break; an embedded
/// quote is doubled. A `None` becomes an empty field rather than the string
/// "null", because a spreadsheet should sort it as empty.
fn csv_field(value: Option<&str>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// The incidents as CSV: the header row, then one line per row.
///
/// CRLF line endings, which is what RFC 4180 specifies and what a spreadsheet
/// on either platform expects.
pub fn incidents_to_csv(rows: &[crate::domain::privacy::PrivacyIncident]) -> String {
    let mut out = String::new();
    out.push_str(&CSV_COLUMNS.join(","));
    out.push_str("\r\n");
    for row in rows {
        let fields = [
            row.id.to_string(),
            row.created_at.to_rfc3339(),
            row.sandbox_id.to_string(),
            csv_field(row.sandbox_name.as_deref()),
            row.detector.as_str().to_string(),
            row.action.as_str().to_string(),
            csv_field(row.configured_action.as_deref()),
            csv_field(Some(row.severity.as_str())),
            csv_field(row.direction.as_deref()),
            csv_field(Some(row.source.as_str())),
            csv_field(row.destination.as_deref()),
            row.cloud_delivery.to_string(),
            csv_field(row.request_id.as_deref()),
            csv_field(row.conversation.as_deref()),
            csv_field(row.node_id.map(|id| id.to_string()).as_deref()),
            csv_field(row.masked_value.as_deref()),
            csv_field(row.replacement.as_deref()),
        ];
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out
}

/// The incidents as JSON: the same rows the list returns, without paging.
fn incidents_to_json(rows: &[crate::domain::privacy::PrivacyIncident]) -> Result<String, ApiError> {
    serde_json::to_string_pretty(&serde_json::json!({
        "items": rows,
        "count": rows.len(),
    }))
    .map_err(|error| ApiError::internal("The export could not be serialised.").with_internal(error.to_string()))
}

/// Export the filtered incidents.
///
/// `PolicyWrite` is checked by the caller (`privacy_service::incidents_for_export`),
/// which is also where the rows are read: one filter, one query, two shapes.
pub async fn export(
    ctx: &ServiceContext,
    principal: &Principal,
    query: IncidentQuery,
    format: ExportFormat,
) -> Result<String, ApiError> {
    let rows = privacy_service::incidents_for_export(ctx, principal, query).await?;
    match format {
        ExportFormat::Csv => Ok(incidents_to_csv(&rows)),
        ExportFormat::Json => incidents_to_json(&rows),
    }
}

/// Counts by action and detector for one sandbox or the environment.
pub async fn summary(
    ctx: &ServiceContext,
    principal: &Principal,
    query: IncidentQuery,
) -> Result<serde_json::Value, ApiError> {
    privacy_service::summary(ctx, principal, query).await
}

/// The window an export or a summary covers, spelled for the file name.
///
/// Pure and public so the handler naming the file does not re-derive the same
/// two dates a second time, and so the test can pin the spelling.
pub fn window_label(from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>>) -> String {
    let day = |at: Option<DateTime<Utc>>| {
        at.map(|value| value.format("%Y%m%d").to_string())
            .unwrap_or_else(|| "start".to_string())
    };
    format!("{}-{}", day(from), day(to))
}

/// The sandbox part of an export file name.
pub fn sandbox_label(sandbox_id: Option<Uuid>) -> String {
    match sandbox_id {
        Some(id) => id.to_string(),
        None => "environment".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::privacy::{Detector, IncidentAction, PrivacyIncident};

    fn incident() -> PrivacyIncident {
        PrivacyIncident {
            id: Uuid::nil(),
            environment_id: Uuid::nil(),
            sandbox_id: Uuid::nil(),
            sandbox_name: Some("desktop-01".to_string()),
            detector: Detector::EmailAddresses,
            action: IncidentAction::Replaced,
            configured_action: Some("replace".to_string()),
            severity: "warning".to_string(),
            masked_value: Some("ad*******om".to_string()),
            value_fingerprint: Some("0".repeat(64)),
            replacement: Some("alex.berger@example.org".to_string()),
            destination: Some("api.anthropic.com".to_string()),
            direction: Some("outbound".to_string()),
            cloud_delivery: true,
            request_id: Some("req-1".to_string()),
            conversation: None,
            node_id: None,
            source: "filter".to_string(),
            revealable: false,
            created_at: "2026-11-01T10:00:00Z".parse().expect("a timestamp"),
        }
    }

    #[test]
    fn the_csv_header_names_every_column_once() {
        let csv = incidents_to_csv(&[]);
        assert_eq!(
            csv,
            "id,created_at,sandbox_id,sandbox_name,detector,action,configured_action,severity,\
             direction,source,destination,cloud_delivery,request_id,conversation,node_id,\
             masked_value,replacement\r\n"
        );
        let header = csv.lines().next().expect("a header row");
        let names: Vec<&str> = header.split(',').collect();
        assert_eq!(names.len(), CSV_COLUMNS.len());
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), names.len(), "a column is repeated");
    }

    #[test]
    fn a_row_is_one_line_per_incident_and_carries_no_plaintext() {
        let csv = incidents_to_csv(&[incident()]);
        let mut lines = csv.lines();
        let _header = lines.next().expect("a header row");
        let row = lines.next().expect("one row");
        assert!(lines.next().is_none(), "one incident is one line");
        assert!(row.contains("ad*******om"));
        assert!(row.contains("alex.berger@example.org"));
        assert!(!row.contains("ada@example.com"));
        assert!(row.starts_with(&Uuid::nil().to_string()));
    }

    #[test]
    fn a_field_with_a_separator_is_quoted_and_a_quote_is_doubled() {
        assert_eq!(csv_field(Some("plain")), "plain");
        assert_eq!(csv_field(None), "");
        assert_eq!(csv_field(Some("a,b")), "\"a,b\"");
        assert_eq!(csv_field(Some("say \"hi\"")), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field(Some("two\nlines")), "\"two\nlines\"");

        let mut row = incident();
        row.sandbox_name = Some("desktop, 01".to_string());
        let csv = incidents_to_csv(&[row]);
        assert!(csv.contains("\"desktop, 01\""));
    }

    #[test]
    fn the_format_reads_its_own_spelling() {
        assert_eq!(ExportFormat::parse("csv"), Some(ExportFormat::Csv));
        assert_eq!(ExportFormat::parse("CSV"), Some(ExportFormat::Csv));
        assert_eq!(ExportFormat::parse(""), Some(ExportFormat::Csv));
        assert_eq!(ExportFormat::parse("json"), Some(ExportFormat::Json));
        assert_eq!(ExportFormat::parse("xlsx"), None);
        assert_eq!(ExportFormat::Csv.content_type(), "text/csv; charset=utf-8");
        assert_eq!(ExportFormat::Json.extension(), "json");
    }

    #[test]
    fn the_file_name_names_the_window_and_the_sandbox() {
        assert_eq!(
            window_label(
                "2026-11-01T00:00:00Z".parse().ok(),
                "2026-11-02T00:00:00Z".parse().ok()
            ),
            "20261101-20261102"
        );
        assert_eq!(window_label(None, None), "start-start");
        assert_eq!(sandbox_label(None), "environment");
        assert_eq!(sandbox_label(Some(Uuid::nil())), Uuid::nil().to_string());
    }
}
