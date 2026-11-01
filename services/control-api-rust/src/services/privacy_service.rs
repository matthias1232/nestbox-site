//! Content privacy (DLP) for sandbox chat content.
//!
//! # What this layer does, and what it refuses to do
//!
//! A sandbox's chat content is scanned for secrets and personal data before it
//! moves. What happens next is the policy's decision (`domain::privacy`), and
//! what was found is recorded as **a masked excerpt and a SHA-256 fingerprint**
//! — never as the value. That last rule is structural rather than a convention:
//! `privacy_incidents` has no column for the value, so no bug here can store one.
//!
//! # Three decisions worth knowing
//!
//! 1. **The scan is hand-written, not regex.** The control API has no `regex`
//!    dependency, and adding one to the deployment image for eleven patterns is
//!    a worse trade than the byte scanners below. Each one validates a checksum
//!    where the format has one (Luhn for cards, mod-97 for IBANs, ISO 7064 for
//!    German tax ids, EAN-13 for Swiss AHV numbers, a weighted sum for Austrian
//!    social-security numbers) and requires a word boundary, so the
//!    false-positive rate is a property of the code and not of the input.
//! 2. **A detector claims its bytes.** A card number is not also a phone number
//!    and an email is not also a hostname: the detectors run in a fixed priority
//!    order and a later one cannot take a span an earlier one claimed. Two
//!    incidents for one secret would double the evidence and the noise.
//! 3. **`review` never refuses.** A reviewer rewrites; only `strict` blocks. The
//!    mode matrix is one function in the domain, and this service never
//!    re-derives it.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

use super::access_control::require;
use super::{privacy_allowlist_service, privacy_org_service, privacy_reveal_service};
use super::ServiceContext;
use crate::domain::auth::{Permission, Principal};
use crate::domain::pagination::{Cursor, CursorKey};
use crate::domain::privacy::{
    Action, Detector, Finding, IncidentAction, Marked, Outcome, PrivacyIncident, PrivacyMode,
    PrivacySettings, PrivacyUpdate, apply,
};
use crate::error::{ApiError, ErrorCode};
use crate::store::postgres::privacy as store;
use crate::store::postgres::privacy::ActionFilter;
use crate::store::TenantScope;

/// The largest number of findings one inspection reports and records.
///
/// Bounded on purpose: a pasted log full of hostnames would otherwise write
/// thousands of incident rows and spend the request in the incident insert loop.
/// The cap is on the *whole* content, so the first matches are the ones recorded
/// — a caller that needs more inspects again with a narrower detector set.
const MAX_FINDINGS: usize = 100;

/// The largest incident page a caller may ask for.
const MAX_INCIDENTS: i64 = 500;

/// The default incident page.
const DEFAULT_INCIDENTS: i64 = 100;

/// How many incident rows one export may carry.
///
/// A download, not a query language: a browser has to be able to open the file,
/// and an unbounded export is a way to copy the whole evidence table in one
/// request. A caller that needs more asks for a shorter window.
const EXPORT_LIMIT: i64 = 10_000;

/// The error code of "this body is bigger than the policy inspects".
///
/// Declared here rather than added to `ErrorCode` because the constant list is
/// one file this package does not own; the value is the contract's spelling, and
/// a client branches on it, not on the sentence.
const PRIVACY_TOO_LARGE: ErrorCode = ErrorCode("privacy.too_large");

/// Which way the content is travelling.
///
/// Outbound content is what the account is usually worried about (it leaves for
/// a provider); inbound content is what arrived from one. The direction does not
/// change the detectors, only the evidence: whether an incident records a cloud
/// delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Content coming into the sandbox, from a model or an operator.
    Inbound,
    /// Content leaving the sandbox, for a model or a provider.
    Outbound,
}

impl Direction {
    /// The wire and audit spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inbound => "inbound",
            Self::Outbound => "outbound",
        }
    }

    /// Read the wire spelling; unknown input is `None`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "inbound" => Some(Self::Inbound),
            "outbound" => Some(Self::Outbound),
            _ => None,
        }
    }
}

/// One finding as the console shows it: what kind, what it looked like, what
/// happened and what would have happened. The masked value is the only trace of
/// the content.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FindingView {
    /// The detector's name, as the settings and the incident row spell it.
    pub detector: String,
    /// First and last characters of the value, stars between.
    pub masked_value: String,
    /// What happened: `blocked`, `redacted`, `replaced` or `allowed`.
    pub action: String,
    /// What the policy asked for, before the mode had its say.
    ///
    /// In `observe` this is the whole answer: `action` says `allowed` and this
    /// says `block`, which is how a reader tells "nothing was found" from "a
    /// block was waived".
    pub configured_action: String,
    /// What took the value's place, or would have taken it: an invented value,
    /// the masked excerpt, or the placeholder. Never the value.
    pub replacement: String,
}

/// The policy facts a proxy needs beside one decision.
///
/// Sent with every inspection so the proxy can act without a second round trip:
/// whether a failure refuses the request, how large a body may be, and whether
/// this sandbox keeps chat records.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct InspectPolicy {
    /// `off`, `observe`, `review` or `strict`.
    pub mode: String,
    /// Whether an inspection that fails refuses instead of letting through.
    pub fail_closed: bool,
    /// The largest body this policy inspects.
    pub max_inspect_bytes: i32,
    /// Whether chat records are kept for this sandbox.
    pub keep_chats: bool,
}

/// The answer to one inspection.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct InspectResult {
    /// False means the caller must not send the content on.
    pub permitted: bool,
    /// `allowed`, `replaced` or `blocked`.
    pub action: String,
    /// The content to send instead. Identical to the input when nothing was
    /// rewritten, and the rewritten text when the request is blocked — a caller
    /// that ignores `permitted` still never forwards a value.
    pub transformed_content: String,
    pub findings: Vec<FindingView>,
    /// The policy in force, so the caller can cache it.
    pub policy: InspectPolicy,
}

/// The SHA-256 of one matched value, as lowercase hex.
///
/// This is the token the domain's placeholder is built from and the column the
/// incident stores: the same value always yields the same fingerprint, so a
/// repeat leaks the same key is visible, and nothing can be recovered from it.
pub fn fingerprint(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A byte span one detector claims in the text.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
}

/// Whether two spans share at least one byte.
fn overlaps(left: Span, right: Span) -> bool {
    left.start < right.end && right.start < left.end
}

/// The order the detectors run in.
///
/// Specific formats come first: an IBAN contains a long digit run and two
/// letters, a card contains a digit run, an email contains a hostname. Running
/// the specific detector first is what keeps the general one from claiming part
/// of it.
const PRIORITY: [Detector; 11] = [
    Detector::Iban,
    Detector::CreditCards,
    Detector::NationalIds,
    Detector::ApiKeys,
    Detector::Credentials,
    Detector::EmailAddresses,
    Detector::IpAddresses,
    Detector::PhoneNumbers,
    Detector::Hostnames,
    Detector::PersonNames,
    Detector::FinancialData,
];

/// Find every value the given detectors recognise, without ever returning the
/// same value twice.
pub fn detect(text: &str, detectors: &[Detector]) -> Vec<Finding> {
    let bytes = text.as_bytes();
    let mut claimed: Vec<Span> = Vec::new();
    let mut findings: Vec<Finding> = Vec::new();
    for detector in PRIORITY {
        if !detectors.contains(&detector) {
            continue;
        }
        for span in scan(text, detector) {
            if span.start >= span.end || span.end > bytes.len() {
                continue;
            }
            // A span is only usable when it starts and ends on a character
            // boundary; every scanner works on ASCII, so this is a guard rather
            // than an expectation.
            if !text.is_char_boundary(span.start) || !text.is_char_boundary(span.end) {
                continue;
            }
            if claimed.iter().any(|existing| overlaps(*existing, span)) {
                continue;
            }
            let value = &text[span.start..span.end];
            if findings
                .iter()
                .any(|finding| finding.detector == detector && finding.value == value)
            {
                claimed.push(span);
                continue;
            }
            claimed.push(span);
            findings.push(Finding::new(detector, value));
            if findings.len() >= MAX_FINDINGS {
                return findings;
            }
        }
    }
    findings
}

/// Run one detector's scanner.
fn scan(text: &str, detector: Detector) -> Vec<Span> {
    let bytes = text.as_bytes();
    match detector {
        Detector::Credentials => scan_credentials(text, bytes),
        Detector::ApiKeys => scan_api_keys(text, bytes),
        Detector::EmailAddresses => scan_emails(bytes),
        Detector::PersonNames => scan_person_names(bytes),
        Detector::IpAddresses => scan_ipv4(bytes),
        Detector::Hostnames => scan_hostnames(bytes),
        Detector::PhoneNumbers => scan_phones(bytes),
        Detector::Iban => scan_ibans(bytes),
        Detector::CreditCards => scan_cards(bytes),
        Detector::NationalIds => scan_national_ids(bytes),
        Detector::FinancialData => scan_financial(text),
    }
}

fn is_alnum(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

/// A word boundary on the left: the value does not continue a word.
fn boundary_before(bytes: &[u8], index: usize) -> bool {
    index == 0 || !is_alnum(bytes[index - 1])
}

/// A word boundary on the right.
fn boundary_after(bytes: &[u8], end: usize) -> bool {
    end >= bytes.len() || !is_alnum(bytes[end])
}

fn is_local_part_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_domain_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')
}

/// `local@domain.tld`, with a real TLD and a boundary on both sides.
fn scan_emails(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'@' {
            continue;
        }
        let mut start = index;
        while start > 0 && is_local_part_byte(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = index + 1;
        while end < bytes.len() && is_domain_byte(bytes[end]) {
            end += 1;
        }
        while end > index + 1 && matches!(bytes[end - 1], b'.' | b'-' | b'_') {
            end -= 1;
        }
        if start == index || end <= index + 1 {
            continue;
        }
        let domain = &bytes[index + 1..end];
        let Some(dot) = domain.iter().rposition(|candidate| *candidate == b'.') else {
            continue;
        };
        if dot == 0 {
            continue;
        }
        let label = &domain[dot + 1..];
        if label.len() < 2 || label.len() > 24 || !label.iter().all(u8::is_ascii_alphabetic) {
            continue;
        }
        spans.push(Span { start, end });
    }
    spans
}

/// The end of an IPv4 address starting at `start`, or `None`.
fn ipv4_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut position = start;
    for octet in 0..4 {
        let begin = position;
        let mut value: u32 = 0;
        while position < bytes.len() && bytes[position].is_ascii_digit() && position - begin < 3 {
            value = value * 10 + u32::from(bytes[position] - b'0');
            position += 1;
        }
        if position == begin || value > 255 {
            return None;
        }
        if octet < 3 {
            if position >= bytes.len() || bytes[position] != b'.' {
                return None;
            }
            position += 1;
        }
    }
    // A trailing digit or dot means a longer dotted run, not an address.
    if position < bytes.len() && (bytes[position].is_ascii_alphanumeric() || bytes[position] == b'.')
    {
        return None;
    }
    Some(position)
}

/// Four octets, each 0–255, at a word boundary.
fn scan_ipv4(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() || !boundary_before(bytes, index) {
            index += 1;
            continue;
        }
        match ipv4_end(bytes, index) {
            Some(end) => {
                spans.push(Span { start: index, end });
                index = end;
            }
            None => {
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
            }
        }
    }
    spans
}

/// Whether an IBAN's mod-97 checksum matches.
///
/// The check is what separates an account number from "DE89" followed by a word:
/// the algorithm moves the country and check digits to the end, maps letters to
/// 10–35, and requires the whole number to be 1 modulo 97.
fn iban_checksum_ok(candidate: &[u8]) -> bool {
    let mut remainder: u32 = 0;
    for byte in candidate[4..].iter().chain(candidate[..4].iter()) {
        if byte.is_ascii_digit() {
            remainder = (remainder * 10 + u32::from(byte - b'0')) % 97;
        } else if byte.is_ascii_uppercase() {
            let value = u32::from(byte - b'A') + 10;
            remainder = (remainder * 100 + value) % 97;
        } else {
            return false;
        }
    }
    remainder == 1
}

/// A country code, two check digits, and 11–30 more characters that pass the
/// mod-97 check.
///
/// Grouped IBANs (`DE89 3704 …`) are not matched: a space inside the number
/// makes it indistinguishable from two numbers in a sentence, and a false
/// positive here refuses a legitimate request.
fn scan_ibans(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        if !bytes[index].is_ascii_uppercase()
            || !boundary_before(bytes, index)
            || !bytes[index + 1].is_ascii_uppercase()
            || !bytes[index + 2].is_ascii_digit()
            || !bytes[index + 3].is_ascii_digit()
        {
            index += 1;
            continue;
        }
        let mut end = index + 4;
        while end < bytes.len() && bytes[end].is_ascii_alphanumeric() && end - index < 34 {
            end += 1;
        }
        let length = end - index;
        if length < 15
            || !boundary_after(bytes, end)
            || !iban_checksum_ok(&bytes[index..end])
        {
            index += 1;
            continue;
        }
        spans.push(Span { start: index, end });
        index = end;
    }
    spans
}

/// Whether a card number satisfies the Luhn check.
///
/// Separators are skipped, so `4111 1111 1111 1111` and `4111111111111111` agree.
fn luhn_ok(candidate: &[u8]) -> bool {
    let mut sum: u32 = 0;
    let mut double = false;
    for byte in candidate.iter().rev() {
        if !byte.is_ascii_digit() {
            continue;
        }
        let mut value = u32::from(byte - b'0');
        if double {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
        double = !double;
    }
    sum > 0 && sum % 10 == 0
}

/// 13–19 digits, optionally grouped, that pass the Luhn check.
fn scan_cards(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() || !boundary_before(bytes, index) {
            index += 1;
            continue;
        }
        let start = index;
        let mut position = index;
        let mut digits = 0usize;
        let mut last_digit_end = index;
        let mut previous_was_digit = false;
        while position < bytes.len() {
            let byte = bytes[position];
            if byte.is_ascii_digit() {
                digits += 1;
                position += 1;
                last_digit_end = position;
                previous_was_digit = true;
                if digits > 19 {
                    break;
                }
            } else if matches!(byte, b' ' | b'-')
                && previous_was_digit
                && position + 1 < bytes.len()
                && bytes[position + 1].is_ascii_digit()
            {
                position += 1;
                previous_was_digit = false;
            } else {
                break;
            }
        }
        let end = last_digit_end;
        if (13..=19).contains(&digits)
            && boundary_after(bytes, end)
            && luhn_ok(&bytes[start..end])
        {
            spans.push(Span { start, end });
            index = end;
        } else {
            index = start + 1;
        }
    }
    spans
}

/// The check digit of a German tax id (Steuerliche Identifikationsnummer).
///
/// ISO 7064 mod 11,10 over the first ten digits: the running product starts at
/// 10, each digit is added to it, and the result is doubled modulo 11. The
/// published algorithm, reproduced exactly — a near miss here would either miss
/// real ids or refuse debit-card-like numbers, and both are worse than no
/// detector.
fn steuer_id_check_digit(digits: &[u8]) -> Option<u8> {
    if digits.len() < 10 {
        return None;
    }
    let mut product: u32 = 10;
    for byte in &digits[..10] {
        let mut sum = (u32::from(byte - b'0') + product) % 10;
        if sum == 0 {
            sum = 10;
        }
        product = (sum * 2) % 11;
    }
    let mut check = 11 - product;
    if check == 10 {
        check = 0;
    }
    Some(check as u8)
}

/// An 11-digit German tax id: no leading zero, and the check digit agrees.
///
/// The official format also asks for one repeated digit among the first ten.
/// That rule is deliberately not enforced: it would refuse a valid number
/// printed with a typo (which is exactly the leak worth recording) and it is the
/// check digit that makes a false positive 1 in 11 instead of 1 in 1.
fn steuer_id_ok(digits: &[u8]) -> bool {
    digits.len() == 11
        && digits[0] != b'0'
        && steuer_id_check_digit(digits) == Some(digits[10] - b'0')
}

/// The EAN-13 check digit that a Swiss AHV number carries.
fn ean13_ok(digits: &[u8]) -> bool {
    if digits.len() != 13 {
        return false;
    }
    let mut sum: u32 = 0;
    for (index, byte) in digits[..12].iter().enumerate() {
        let value = u32::from(byte - b'0');
        sum += if index % 2 == 0 { value } else { value * 3 };
    }
    (10 - sum % 10) % 10 == u32::from(digits[12] - b'0')
}

/// A Swiss AHV/AVS number: `756.` and ten more digits with an EAN-13 check.
fn ahv_ok(digits: &[u8]) -> bool {
    digits.len() == 13 && digits.starts_with(b"756") && ean13_ok(digits)
}

/// An Austrian social-security number: ten digits with a weighted check.
///
/// Weights 3, 7, 9, 5, 8, 4, 2, 1, 6 on the first nine digits, modulo 11. A
/// remainder of 10 has no check digit, so such a number cannot exist and is
/// rejected rather than mapped to 0.
fn austrian_sv_ok(digits: &[u8]) -> bool {
    const WEIGHTS: [u32; 9] = [3, 7, 9, 5, 8, 4, 2, 1, 6];
    if digits.len() != 10 {
        return false;
    }
    let mut sum: u32 = 0;
    for (byte, weight) in digits[..9].iter().zip(WEIGHTS.iter()) {
        sum += u32::from(byte - b'0') * weight;
    }
    let check = sum % 11;
    check != 10 && check == u32::from(digits[9] - b'0')
}

/// Whether the nine digits of a US SSN are a number the SSA ever issued.
///
/// Area 000, 666 and 900–999, group 00 and serial 0000 are never assigned, so
/// excluding them costs nothing and keeps a placeholder like `000-00-0000` out
/// of the incident list.
fn ssn_digits_ok(digits: &[u8]) -> bool {
    if digits.len() != 9 {
        return false;
    }
    let area = &digits[..3];
    let group = &digits[3..5];
    let serial = &digits[5..];
    area != b"000" && area != b"666" && area[0] != b'9' && group != b"00" && serial != b"0000"
}

/// Whether a run of digits and separators is one of the four national numbers.
///
/// The shapes are disjoint by length and separator, so one function can answer
/// for all four and the scanner stays a single pass.
fn national_id_matches(raw: &[u8], digits: &[u8]) -> bool {
    match digits.len() {
        // `756.1234.5678.97` and `7561234567897`.
        13 => ahv_ok(digits),
        // `65929970489`.
        11 => steuer_id_ok(digits),
        // `2468013579`.
        10 => austrian_sv_ok(digits),
        // `123-45-6789`: nine digits, two dashes in fixed places.
        9 => {
            raw.len() == 11
                && raw[3] == b'-'
                && raw[6] == b'-'
                && ssn_digits_ok(digits)
        }
        _ => false,
    }
}

/// A national identification or tax number.
///
/// Runs of digits with `.` or `-` inside are collected once and then matched
/// against all four formats, so an AHV number is not also read as three IP
/// addresses and an SSN is not also a phone number. Every candidate needs a
/// checksum, which is what keeps this detector usable: an 11-digit order number
/// is not a tax id unless its check digit says so.
fn scan_national_ids(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() || !boundary_before(bytes, index) {
            index += 1;
            continue;
        }
        let start = index;
        let mut position = index;
        let mut digits: Vec<u8> = Vec::new();
        while position < bytes.len() {
            let byte = bytes[position];
            if byte.is_ascii_digit() {
                digits.push(byte);
                position += 1;
            } else if matches!(byte, b'.' | b'-')
                && digits.len() < 13
                && position + 1 < bytes.len()
                && bytes[position + 1].is_ascii_digit()
            {
                position += 1;
            } else {
                break;
            }
        }
        if digits.len() > 13 {
            // A long digit run is not one of these numbers, and rescanning it
            // from every offset would turn a pasted blob into quadratic work.
            index = position;
            continue;
        }
        if !boundary_after(bytes, position) {
            index = start + 1;
            continue;
        }
        if national_id_matches(&bytes[start..position], &digits) {
            spans.push(Span {
                start,
                end: position,
            });
            index = position;
        } else {
            index = start + 1;
        }
    }
    spans
}

/// A phone number: 7–15 digits, and a shape a bare number does not have.
///
/// Either a leading `+` or at least one separator is required. A plain ten-digit
/// run is how an account number, a build id and a timestamp look too, and a
/// detector that flags all of those is turned off within a week.
fn scan_phones(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let first = bytes[index];
        let starts = (first.is_ascii_digit() || first == b'+' || first == b'(')
            && boundary_before(bytes, index);
        if !starts {
            index += 1;
            continue;
        }
        let start = index;
        let mut position = index;
        let mut digits = 0usize;
        let mut separators = 0usize;
        let mut last_digit_end = index;
        let leading_plus = first == b'+';
        if leading_plus {
            position += 1;
            if position >= bytes.len()
                || !(bytes[position].is_ascii_digit() || bytes[position] == b'(')
            {
                index += 1;
                continue;
            }
        }
        while position < bytes.len() {
            let byte = bytes[position];
            if byte.is_ascii_digit() {
                digits += 1;
                position += 1;
                last_digit_end = position;
                if digits > 15 {
                    break;
                }
            } else if matches!(byte, b' ' | b'-' | b'.')
                && position + 1 < bytes.len()
                && bytes[position + 1].is_ascii_digit()
            {
                separators += 1;
                position += 1;
            } else if matches!(byte, b'(' | b')') {
                separators += 1;
                position += 1;
            } else {
                break;
            }
        }
        let end = last_digit_end;
        if (7..=15).contains(&digits)
            && (leading_plus || separators > 0)
            && boundary_after(bytes, end)
        {
            spans.push(Span { start, end });
            index = end;
        } else {
            index = start + 1;
        }
    }
    spans
}

/// File extensions that look like a TLD and are not one.
///
/// Without this list every `report.txt` and `main.rs` in a pasted log becomes a
/// hostname. The list is a heuristic with a cost: an environment that really
/// talks to `.io`-style new TLDs is unaffected, one that talks to `.local`
/// internal names gets a match, and one that pastes `notes.md` does not.
const FILE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "json", "txt", "md", "yaml", "yml", "xml",
    "html", "htm", "pdf", "zip", "tar", "gz", "csv", "tsv", "log", "rs", "py", "js", "ts", "sh",
    "so", "dll", "exe", "bin", "img", "iso", "mp4", "webm", "wav", "mp3", "toml", "lock", "sql",
    "env", "cfg", "conf", "ini", "bak", "tmp", "dat",
];

fn is_host_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')
}

/// Whether a dotted run is shaped like a hostname: two to eight labels, an
/// alphabetic last label, and not a dotted quad or a file name.
fn hostname_shape_ok(candidate: &[u8]) -> bool {
    let labels: Vec<&[u8]> = candidate.split(|byte| *byte == b'.').collect();
    if labels.len() < 2 || labels.len() > 8 {
        return false;
    }
    if labels
        .iter()
        .any(|label| label.is_empty() || label.len() > 63)
    {
        return false;
    }
    if labels
        .iter()
        .all(|label| label.iter().all(u8::is_ascii_digit))
    {
        return false;
    }
    if labels
        .iter()
        .any(|label| label[0] == b'-' || label[label.len() - 1] == b'-')
    {
        return false;
    }
    let Some(tld) = labels.last() else {
        return false;
    };
    if tld.len() < 2 || tld.len() > 24 || !tld.iter().all(u8::is_ascii_alphabetic) {
        return false;
    }
    let tld = String::from_utf8_lossy(tld).to_ascii_lowercase();
    !FILE_EXTENSIONS.contains(&tld.as_str())
}

/// A dotted name with a plausible last label.
fn scan_hostnames(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if !is_host_byte(bytes[index]) || !boundary_before(bytes, index) {
            index += 1;
            continue;
        }
        let start = index;
        let mut end = index;
        while end < bytes.len() && is_host_byte(bytes[end]) {
            end += 1;
        }
        while end > start && matches!(bytes[end - 1], b'.' | b'-') {
            end -= 1;
        }
        if end > start && hostname_shape_ok(&bytes[start..end]) && boundary_after(bytes, end) {
            spans.push(Span { start, end });
            index = end;
        } else {
            index = start + 1;
        }
    }
    spans
}

/// Words that are capitalised for grammar rather than because they are a name.
const NAME_STOPWORDS: &[&str] = &[
    "The", "This", "That", "These", "Those", "There", "Then", "Dear", "Hello", "Hi", "Hey",
    "Regards", "Thanks", "Thank", "Note", "Warning", "Error", "Summary", "Chapter", "Section",
    "Step", "Example", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
    "Sunday", "January", "February", "March", "April", "May", "June", "July", "August",
    "September", "October", "November", "December",
];

/// Every run of alphabetic characters, with its span.
fn words_of(bytes: &[u8]) -> Vec<Span> {
    let mut words = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_alphabetic() {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len()
            && (bytes[index].is_ascii_alphabetic() || bytes[index] == b'\'')
        {
            index += 1;
        }
        words.push(Span { start, end: index });
    }
    words
}

/// `Marcus`, not `MARCUS` and not `marcus`.
fn is_capitalised_word(word: &[u8]) -> bool {
    if word.len() < 2 || word.len() > 24 {
        return false;
    }
    if !word[0].is_ascii_uppercase() {
        return false;
    }
    word[1..].iter().all(u8::is_ascii_lowercase)
}

/// Two capitalised words separated by one space.
///
/// This is the weakest detector and it says so: names have no checksum, and the
/// alternative — a model call — is a dependency this layer does not have. The
/// stopwords and the strict capitalisation rule are what keep it from flagging
/// every heading.
fn scan_person_names(bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let words = words_of(bytes);
    for pair in words.windows(2) {
        let first = pair[0];
        let second = pair[1];
        if &bytes[first.end..second.start] != b" " {
            continue;
        }
        let left = &bytes[first.start..first.end];
        let right = &bytes[second.start..second.end];
        if !is_capitalised_word(left) || !is_capitalised_word(right) {
            continue;
        }
        if NAME_STOPWORDS.iter().any(|word| word.as_bytes() == left)
            || NAME_STOPWORDS.iter().any(|word| word.as_bytes() == right)
        {
            continue;
        }
        spans.push(Span {
            start: first.start,
            end: second.end,
        });
    }
    spans
}

/// The currency symbols and codes an amount is written with.
const CURRENCY_SYMBOLS: [char; 4] = ['$', '€', '£', '¥'];
const CURRENCY_CODES: &[&str] = &["USD", "EUR", "GBP", "CHF", "JPY", "CAD", "AUD"];

/// The end of an amount: digits with thousands separators and a decimal part.
fn amount_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut position = start;
    let mut digits = 0usize;
    while position < bytes.len() {
        if bytes[position].is_ascii_digit() {
            digits += 1;
            position += 1;
        } else if matches!(bytes[position], b',' | b'.')
            && position + 1 < bytes.len()
            && bytes[position + 1].is_ascii_digit()
        {
            position += 1;
        } else {
            break;
        }
    }
    if digits == 0 {
        None
    } else {
        Some(position)
    }
}

/// A money amount: `$1,240.00`, `€900`, `1200 USD`.
fn scan_financial(text: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let offsets: Vec<(usize, char)> = text.char_indices().collect();
    for (index, (position, character)) in offsets.iter().enumerate() {
        if !CURRENCY_SYMBOLS.contains(character) {
            continue;
        }
        let Some((next, _)) = offsets.get(index + 1) else {
            continue;
        };
        if !bytes[*next].is_ascii_digit() {
            continue;
        }
        if let Some(end) = amount_end(bytes, *next) {
            spans.push(Span {
                start: *position,
                end,
            });
        }
    }
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() || !boundary_before(bytes, index) {
            index += 1;
            continue;
        }
        let Some(end) = amount_end(bytes, index) else {
            index += 1;
            continue;
        };
        let mut position = end;
        if position < bytes.len() && bytes[position] == b' ' {
            position += 1;
        }
        if position + 3 <= bytes.len() {
            let code = &bytes[position..position + 3];
            if CURRENCY_CODES.iter().any(|known| known.as_bytes() == code)
                && boundary_after(bytes, position + 3)
            {
                spans.push(Span {
                    start: index,
                    end: position + 3,
                });
            }
        }
        index = end;
    }
    spans
}

/// The keywords that introduce an assigned secret.
const CREDENTIAL_KEYWORDS: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "secret",
    "client_secret",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "private_key",
    "token",
];

/// The characters a secret value may contain. Quotes, `&`, `;` and whitespace
/// end it, so a query string or a JSON body stops at its own delimiter.
fn is_secret_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'_' | b'-' | b'.' | b'!' | b'@' | b'#' | b'$' | b'%' | b'^' | b'*' | b'+' | b'/'
                | b'~' | b'?'
        )
}

/// The value of a `key = value` / `key: value` assignment, if there is one.
fn assignment_value(bytes: &[u8], mut position: usize) -> Option<Span> {
    while position < bytes.len() && bytes[position] == b' ' {
        position += 1;
    }
    if position >= bytes.len() || !matches!(bytes[position], b'=' | b':') {
        return None;
    }
    position += 1;
    while position < bytes.len()
        && matches!(bytes[position], b' ' | b'"' | b'\'' | b'`')
    {
        position += 1;
    }
    let start = position;
    while position < bytes.len() && is_secret_byte(bytes[position]) {
        position += 1;
    }
    if position - start < 4 {
        return None;
    }
    Some(Span { start, end: position })
}

/// A PEM private-key block, bounded so a huge paste cannot become one finding.
fn pem_block(text: &str) -> Option<Span> {
    let mut search = 0;
    while search < text.len() {
        let found = text[search..].find("-----BEGIN ")?;
        let start = search + found;
        let header_end = text[start..]
            .find('\n')
            .map(|offset| start + offset)
            .unwrap_or(text.len());
        let header = &text[start..header_end];
        if header.contains("PRIVATE KEY") {
            let body_start = (header_end + 1).min(text.len());
            if let Some(offset) = text[body_start..].find("-----END ") {
                let marker = body_start + offset;
                let line_end = text[marker..]
                    .find('\n')
                    .map(|rest| marker + rest)
                    .unwrap_or(text.len());
                let end = line_end.min(start + 4096);
                if end > start {
                    return Some(Span { start, end });
                }
            }
        }
        search = header_end.max(start + 1);
    }
    None
}

/// An assigned password, token or key, and a PEM private-key block.
///
/// A blocker by default: these are the values that end an incident report.
fn scan_credentials(text: &str, bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    let lowered = text.to_ascii_lowercase();
    for keyword in CREDENTIAL_KEYWORDS {
        for (position, _) in lowered.match_indices(keyword) {
            if !boundary_before(bytes, position) {
                continue;
            }
            let after = position + keyword.len();
            // `passwords=`, `tokens=` and `secretive` are not assignments.
            if after < bytes.len() && is_alnum(bytes[after]) {
                continue;
            }
            if let Some(span) = assignment_value(bytes, after) {
                spans.push(span);
            }
        }
    }
    if let Some(span) = pem_block(text) {
        spans.push(span);
    }
    spans
}

/// The prefixes providers give their keys, so a key is recognised by its shape.
const API_KEY_PREFIXES: &[&str] = &[
    "sk-",
    "sk_live_",
    "sk_test_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "AKIA",
    "ASIA",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "AIza",
    "glpat-",
];

fn is_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

fn is_base64url(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

/// The end of a JSON Web Token's three segments, starting after its `eyJ`.
fn jwt_end(bytes: &[u8], mut position: usize) -> Option<usize> {
    for segment in 0..3 {
        let start = position;
        while position < bytes.len() && is_base64url(bytes[position]) {
            position += 1;
        }
        if position - start < 6 {
            return None;
        }
        if segment == 2 {
            return Some(position);
        }
        if position >= bytes.len() || bytes[position] != b'.' {
            return None;
        }
        position += 1;
    }
    None
}

/// A prefixed provider key, or a JWT.
fn scan_api_keys(text: &str, bytes: &[u8]) -> Vec<Span> {
    let mut spans = Vec::new();
    for prefix in API_KEY_PREFIXES {
        for (position, matched) in text.match_indices(prefix) {
            if !boundary_before(bytes, position) {
                continue;
            }
            let mut end = position + matched.len();
            while end < bytes.len() && is_key_byte(bytes[end]) {
                end += 1;
            }
            if end - (position + matched.len()) < 12 {
                continue;
            }
            spans.push(Span { start: position, end });
        }
    }
    for (position, matched) in text.match_indices("eyJ") {
        if !boundary_before(bytes, position) {
            continue;
        }
        if let Some(end) = jwt_end(bytes, position + matched.len()) {
            spans.push(Span { start: position, end });
        }
    }
    spans
}

/// One incident the evaluation wants written.
///
/// `value` is the matched text, held only between the decision and the insert:
/// the reveal holder needs it once, and it is dropped with the evaluation. The
/// `Debug` below is written by hand so a stray log line cannot print it.
struct IncidentDraft {
    detector: Detector,
    action: IncidentAction,
    configured_action: Action,
    masked_value: String,
    value_fingerprint: String,
    replacement: String,
    value: String,
}

impl std::fmt::Debug for IncidentDraft {
    /// Prints the detector and the mask, never the value.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IncidentDraft")
            .field("detector", &self.detector)
            .field("action", &self.action)
            .field("configured_action", &self.configured_action)
            .finish()
    }
}

/// The whole answer of one inspection, before anything is written.
struct Evaluation {
    outcome: Outcome,
    incidents: Vec<IncidentDraft>,
    /// Whether this content counted as a delivery to a cloud destination; one
    /// answer for every incident of the same evaluation.
    delivered: bool,
}

/// The pairs `(detector, fingerprint)` an allowlist exempts.
///
/// A type alias rather than the raw set, because every call site would otherwise
/// have to remember that the pair is spelled exactly as the detector's wire name
/// and the lowercase hex fingerprint.
type AllowedPairs = std::collections::HashSet<(String, String)>;

/// Whether the content counts as a delivery to a cloud destination.
///
/// Three cases, and each is a decision:
///
/// * a blocked request delivered nothing, so `false`;
/// * `observe` delivered the content unchanged, so `true` — the incident exists
///   precisely to record that the payload left as it was;
/// * `review` and `strict` deliver a rewritten payload, so the destination and
///   the direction decide.
fn cloud_delivery(
    mode: PrivacyMode,
    direction: Direction,
    destination: Option<&str>,
    blocked: bool,
) -> bool {
    if blocked {
        return false;
    }
    match mode {
        PrivacyMode::Off => false,
        PrivacyMode::Observe => true,
        PrivacyMode::Review | PrivacyMode::Strict => {
            direction == Direction::Outbound && destination.is_some()
        }
    }
}

/// The findings of one text, each with its fingerprint, minus what the
/// allowlist exempts.
///
/// The allowlist is applied here and not in [`apply`] because an exempted value
/// is not a finding at all: it must neither be rewritten nor recorded, and a
/// decision that exists only to be dropped would still spend the row.
fn marked_for(content: &str, detectors: &[Detector], allowed: &AllowedPairs) -> Vec<Marked> {
    detect(content, detectors)
        .into_iter()
        .filter_map(|finding| {
            let token = fingerprint(&finding.value);
            let exempt = allowed.contains(&(finding.detector.as_str().to_string(), token.clone()));
            if exempt {
                return None;
            }
            Some(Marked::new(finding, token))
        })
        .collect()
}

/// Scan and decide, without touching the database.
///
/// Pure so the whole mode matrix is a unit test, and so a caller can preview
/// what a policy would do to a document before saving it.
fn evaluate(
    settings: &PrivacySettings,
    direction: Direction,
    destination: Option<&str>,
    content: &str,
    allowed: &AllowedPairs,
) -> Evaluation {
    if settings.mode == PrivacyMode::Off {
        return Evaluation {
            outcome: Outcome {
                action: Action::Allow,
                permitted: true,
                transformed: content.to_string(),
                decisions: Vec::new(),
            },
            incidents: Vec::new(),
            delivered: false,
        };
    }

    let detectors = settings.enabled_detectors();
    let marked = marked_for(content, &detectors, allowed);
    let outcome = apply(settings, &marked, content);
    let delivered = cloud_delivery(
        settings.mode,
        direction,
        destination,
        outcome.action == Action::Block,
    );
    // `apply` yields exactly one decision per finding, in the order the
    // findings arrived (`Outcome::decisions` promises it), so the value that
    // produced a decision is the entry at the same index.
    let incidents = outcome
        .decisions
        .iter()
        .zip(marked.iter())
        .map(|(decision, entry)| IncidentDraft {
            detector: decision.detector,
            action: decision.incident_action(),
            configured_action: decision.action,
            masked_value: decision.masked_value.clone(),
            value_fingerprint: decision.token.clone(),
            replacement: decision.replacement().to_string(),
            value: entry.finding.value.clone(),
        })
        .collect();

    Evaluation {
        outcome,
        incidents,
        delivered,
    }
}

/// The settings that apply to a sandbox: its own row, else the environment
/// default, else the organisation baseline, else the built-in strict policy.
///
/// The order is the product promise, and the last step is why an environment
/// that never opened the screen is still protected: absence of a row is the
/// strict policy, not "no policy". A layer wins as a whole — a saved row names
/// every field — which is what "the sandbox overrides the environment overrides
/// the organisation" means to an operator looking at three screens.
///
/// An unreadable organisation row is logged and treated as absent. Failing to
/// read the weakest layer must not fail an inspection, and the fallback is the
/// narrow reading, never a wider one.
async fn resolve_settings(
    ctx: &ServiceContext,
    scope: &mut TenantScope<'_>,
    sandbox_id: Option<Uuid>,
) -> Result<PrivacySettings, ApiError> {
    if let Some(sandbox_id) = sandbox_id {
        if let Some(settings) = store::settings_for(scope, Some(sandbox_id))
            .await
            .map_err(ApiError::from)?
        {
            return Ok(settings);
        }
    }
    if let Some(settings) = store::settings_for(scope, None)
        .await
        .map_err(ApiError::from)?
    {
        return Ok(settings);
    }
    match privacy_org_service::org_settings(ctx, scope.environment_id()).await {
        Ok(Some(org)) => Ok(PrivacySettings::from_layer_json(&org)),
        Ok(None) => Ok(PrivacySettings::strict_default()),
        Err(error) => {
            tracing::warn!(
                code = error.code.0,
                "the organisation privacy baseline is unreadable; the code default applies"
            );
            Ok(PrivacySettings::strict_default())
        }
    }
}

/// The settings a sandbox would use, and whether they are its own.
///
/// A returned `sandbox_id: None` means the row is the environment default the
/// sandbox inherits; `updated_at: None` means nothing was ever saved and the
/// built-in strict policy applies.
pub async fn effective_settings(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Option<Uuid>,
) -> Result<PrivacySettings, ApiError> {
    require(principal, Permission::TelemetryRead)?;
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let settings = resolve_settings(ctx, &mut scope, sandbox_id).await?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(settings)
}

/// Save the policy for the environment (`sandbox_id: None`) or one sandbox.
///
/// `PolicyWrite`, not a sandbox permission: the environment row is what every
/// sandbox inherits, so writing it is a policy act. The body cannot name the
/// scope or the actor — both come from the path and the principal.
pub async fn set_settings(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Option<Uuid>,
    update: PrivacyUpdate,
) -> Result<PrivacySettings, ApiError> {
    require(principal, Permission::PolicyWrite)?;
    update.validate().map_err(ApiError::validation)?;

    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    if let Some(sandbox_id) = sandbox_id {
        if !store::sandbox_exists(&mut scope, sandbox_id)
            .await
            .map_err(ApiError::from)?
        {
            return Err(ApiError::not_found(
                ErrorCode::SANDBOX_NOT_FOUND,
                "No such sandbox in this environment.",
            ));
        }
    }
    let mut settings = update.into_settings(sandbox_id);
    settings.updated_by = Some(principal.user_id);
    store::save_settings(&mut scope, &settings)
        .await
        .map_err(ApiError::from)?;
    crate::store::postgres::audit::record(
        &mut scope,
        crate::store::postgres::audit::NewAuditEvent {
            actor_id: Some(principal.user_id),
            actor_label: &principal.display_name,
            kind: "privacy.settings",
            subject_type: Some(if sandbox_id.is_some() { "sandbox" } else { "environment" }),
            subject_id: Some(sandbox_id.unwrap_or(principal.environment_id)),
            detail: &json!({
                "mode": settings.mode.as_str(),
                "detectors": settings.detectors.iter().map(|detector| detector.as_str()).collect::<Vec<_>>(),
                "block_cloud_egress": settings.block_cloud_egress,
                "retention_days": settings.retention_days,
                "allow_reveal": settings.allow_reveal,
                "keep_chats": settings.keep_chats,
                "chat_retention_days": settings.chat_retention_days,
                "fail_closed": settings.fail_closed,
                "max_inspect_bytes": settings.max_inspect_bytes,
                "overrides": settings.actions.len(),
            }),
            request_id: None,
        },
    )
    .await
    .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;

    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let stored = store::settings_for(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    stored.ok_or_else(|| ApiError::internal("The privacy settings were not written."))
}

/// Drop a sandbox's override so it inherits the environment default again.
///
/// Returns whether an override existed: "inherit again" is idempotent, but the
/// audit trail should be able to say whether anything changed.
pub async fn clear_settings(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Uuid,
) -> Result<bool, ApiError> {
    require(principal, Permission::PolicyWrite)?;
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    if !store::sandbox_exists(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?
    {
        return Err(ApiError::not_found(
            ErrorCode::SANDBOX_NOT_FOUND,
            "No such sandbox in this environment.",
        ));
    }
    let removed = store::delete_override(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    crate::store::postgres::audit::record(
        &mut scope,
        crate::store::postgres::audit::NewAuditEvent {
            actor_id: Some(principal.user_id),
            actor_label: &principal.display_name,
            kind: "privacy.inherit",
            subject_type: Some("sandbox"),
            subject_id: Some(sandbox_id),
            detail: &json!({ "removed": removed }),
            request_id: None,
        },
    )
    .await
    .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(removed)
}

/// One piece of content to inspect, with the context the incident row keeps.
///
/// A struct rather than nine positional arguments: `request_id` and
/// `conversation` are both optional strings and both belong to the same
/// sentence, and a caller that swapped them would still compile.
pub struct InspectInput<'a> {
    /// The sandbox whose policy applies.
    pub sandbox_id: Uuid,
    /// Which way the content is travelling.
    pub direction: Direction,
    /// The text itself.
    pub content: &'a str,
    /// Where it is going, when the caller named a destination.
    pub destination: Option<&'a str>,
    /// The accounting proxy's request id, so the incident matches a usage row.
    pub request_id: Option<&'a str>,
    /// The conversation or session the content belongs to.
    pub conversation: Option<&'a str>,
    /// Which path produced the finding: `filter`, `document` or `ai_rescan`.
    pub source: &'a str,
}

impl<'a> InspectInput<'a> {
    /// The plain case: one body of one sandbox, from the filter.
    pub fn new(sandbox_id: Uuid, direction: Direction, content: &'a str) -> Self {
        Self {
            sandbox_id,
            direction,
            content,
            destination: None,
            request_id: None,
            conversation: None,
            source: "filter",
        }
    }
}

/// Inspect one piece of content and record what it found.
///
/// `TelemetryRead` rather than a sandbox permission: this is the path a gateway
/// calls on behalf of a sandbox's own traffic, and what it returns about the
/// content is evidence, not configuration. The content itself is the caller's —
/// it is inspected and handed back rewritten, never stored.
///
/// Three rules the caller can rely on:
///
/// * content up to the policy's `max_inspect_bytes` is inspected; more gets 413
///   `privacy.too_large`, so the caller decides what to do with a body this
///   policy refuses to look at instead of guessing;
/// * an allowlisted `(detector, fingerprint)` writes no row and is never
///   rewritten;
/// * with `allow_reveal` on in `observe` or `review`, the value is held
///   encrypted for one showing and the incident says so.
pub async fn inspect(
    ctx: &ServiceContext,
    principal: &Principal,
    input: InspectInput<'_>,
) -> Result<InspectResult, ApiError> {
    require(principal, Permission::TelemetryRead)?;
    let destination = input.destination.filter(|value| !value.trim().is_empty());

    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    if !store::sandbox_exists(&mut scope, input.sandbox_id)
        .await
        .map_err(ApiError::from)?
    {
        return Err(ApiError::not_found(
            ErrorCode::SANDBOX_NOT_FOUND,
            "No such sandbox in this environment.",
        ));
    }
    let settings = resolve_settings(ctx, &mut scope, Some(input.sandbox_id)).await?;
    let cap = settings.max_inspect_bytes.max(1) as usize;
    if input.content.len() > cap {
        return Err(ApiError::new(
            axum::http::StatusCode::PAYLOAD_TOO_LARGE,
            PRIVACY_TOO_LARGE,
            format!("The content is larger than this policy inspects ({cap} bytes)."),
        ));
    }
    let allowed = privacy_allowlist_service::allowed(
        ctx,
        scope.environment_id(),
        Some(input.sandbox_id),
    )
    .await?;
    let evaluation = evaluate(
        &settings,
        input.direction,
        destination,
        input.content,
        &allowed,
    );
    let reveal = settings.allow_reveal
        && matches!(settings.mode, PrivacyMode::Observe | PrivacyMode::Review);
    // The holders are written after the commit: the reveal table's foreign key
    // points at the incident row, and a value that cannot be attached to a
    // committed incident is a value nobody may rightly read back. The pair
    // lives here only between the insert and the holder write.
    let mut holders: Vec<(Uuid, String)> = Vec::new();
    for incident in &evaluation.incidents {
        let id = store::insert_incident(
            &mut scope,
            store::NewIncident {
                sandbox_id: input.sandbox_id,
                detector: incident.detector,
                action: incident.action,
                configured_action: incident.configured_action.as_str(),
                severity: incident.action.severity(),
                masked_value: &incident.masked_value,
                value_fingerprint: &incident.value_fingerprint,
                replacement: Some(incident.replacement.as_str()),
                destination,
                direction: input.direction.as_str(),
                cloud_delivery: evaluation.delivered,
                request_id: input.request_id,
                conversation: input.conversation,
                source: input.source,
            },
        )
        .await
        .map_err(ApiError::from)?;
        if reveal {
            holders.push((id, incident.value.clone()));
        }
    }
    scope.commit().await.map_err(ApiError::from)?;

    for (id, value) in holders {
        // Encrypted by the reveal service (ADR 0037); this is the only moment
        // the value still exists. A holder that cannot be written is not worth
        // failing the request over: the incident is the evidence, the reveal is
        // the convenience.
        if let Err(error) = privacy_reveal_service::hold(
            ctx,
            principal.environment_id,
            id,
            &value,
        )
        .await
        {
            tracing::warn!(code = error.code.0, "privacy reveal holder not written");
        }
    }

    Ok(view(evaluation, &settings))
}

/// The wire shape of one evaluation.
///
/// Split out of [`inspect`] so the mapping from a decision to a finding view —
/// which is what the console reads — is testable without a database.
fn view(evaluation: Evaluation, settings: &PrivacySettings) -> InspectResult {
    let findings: Vec<FindingView> = evaluation
        .outcome
        .decisions
        .iter()
        .map(|decision| FindingView {
            detector: decision.detector.as_str().to_string(),
            masked_value: decision.masked_value.clone(),
            action: decision.incident_action().as_str().to_string(),
            configured_action: decision.action.as_str().to_string(),
            replacement: decision.replacement().to_string(),
        })
        .collect();
    InspectResult {
        permitted: evaluation.outcome.permitted,
        action: evaluation.outcome.action_str().to_string(),
        transformed_content: evaluation.outcome.transformed,
        findings,
        policy: InspectPolicy {
            mode: settings.mode.as_str().to_string(),
            fail_closed: settings.fail_closed,
            max_inspect_bytes: settings.max_inspect_bytes,
            keep_chats: settings.keep_chats,
        },
    }
}

/// The filters a console list or export may name, as they arrived on the wire.
///
/// Strings, because that is what a query string carries; the translation into
/// the store's typed filter happens in [`incident_filter`], which is also where
/// an unknown value becomes a 422 instead of a silently empty page.
#[derive(Debug, Clone, Default)]
pub struct IncidentQuery {
    /// One sandbox, or the whole environment when `None`.
    pub sandbox_id: Option<Uuid>,
    /// One detector's name.
    pub detector: Option<String>,
    /// `blocked`, `replaced`, `redacted`, `allowed`, `would_block`,
    /// `would_replace`, or a configured action name.
    pub action: Option<String>,
    /// `filter`, `document` or `ai_rescan`.
    pub source: Option<String>,
    /// Only this time and newer.
    pub from: Option<DateTime<Utc>>,
    /// Only this time and older.
    pub to: Option<DateTime<Utc>>,
}

/// Translate the wire filters into the store's.
///
/// The one piece of vocabulary worth the code: `would_block` is not a row value
/// — it is "the policy configured a block, and the row says the content went
/// through". A bare configured value (`block`, `replace`) means the same thing,
/// because the question a reader asks with it is what the policy wanted. Asking
/// for what actually happened uses the applied spellings (`blocked`, …), which
/// are the ones the incident row stores.
fn incident_filter(query: &IncidentQuery) -> Result<store::IncidentFilter, ApiError> {
    let action = match query.action.as_deref().map(str::trim) {
        None | Some("") => None,
        Some("would_block") => Some(ActionFilter::Waived(vec!["block".to_string()])),
        Some("would_replace") => Some(ActionFilter::Waived(vec![
            "replace".to_string(),
            "redact".to_string(),
        ])),
        Some("would_redact") => Some(ActionFilter::Waived(vec!["redact".to_string()])),
        Some(value) if IncidentAction::parse(value).is_some() => {
            Some(ActionFilter::Applied(vec![value.to_string()]))
        }
        Some(value) if Action::parse(value).is_some() => {
            Some(ActionFilter::Waived(vec![value.to_string()]))
        }
        Some(other) => {
            return Err(ApiError::validation(format!(
                "action must be blocked, replaced, redacted, allowed, would_block or would_replace, not '{other}'."
            )))
        }
    };
    let detector = match query.detector.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(value) => {
            if Detector::parse(value).is_none() {
                return Err(ApiError::validation(format!(
                    "'{value}' is not a detector."
                )));
            }
            Some(value.to_string())
        }
    };
    let source = match query.source.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(value @ ("filter" | "document" | "ai_rescan")) => Some(value.to_string()),
        Some(other) => {
            return Err(ApiError::validation(format!(
                "source must be filter, document or ai_rescan, not '{other}'."
            )))
        }
    };
    Ok(store::IncidentFilter {
        sandbox_id: query.sandbox_id,
        detector,
        action,
        source,
        from: query.from,
        to: query.to,
    })
}

/// One page of incidents: the rows and the cursor for the next page.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct IncidentPage {
    /// The rows, newest first.
    pub items: Vec<PrivacyIncident>,
    /// `None` means this was the last page.
    pub next_cursor: Option<String>,
}

/// The incidents one environment holds, filtered and paged.
///
/// `sandbox_id` is optional on purpose: the review's missing feature was a view
/// across the environment ("what left which box"), and a list that requires a
/// sandbox could not answer it. `TelemetryRead` is the viewer permission, and the
/// rows are tenant-scoped by the transaction, so a member sees what row-level
/// security lets them see.
pub async fn incidents(
    ctx: &ServiceContext,
    principal: &Principal,
    query: IncidentQuery,
    cursor: Option<String>,
    limit: i64,
) -> Result<IncidentPage, ApiError> {
    require(principal, Permission::TelemetryRead)?;
    let filter = incident_filter(&query)?;
    let limit = if limit <= 0 {
        DEFAULT_INCIDENTS
    } else {
        limit.min(MAX_INCIDENTS)
    };
    let cursor = match cursor {
        None => None,
        Some(encoded) => {
            let decoded = Cursor::decode(&encoded)
                .ok_or_else(|| ApiError::validation("The cursor is not valid."))?;
            match decoded.key {
                CursorKey::Timestamp(at) => Some((at, decoded.id)),
                CursorKey::Text(_) => {
                    return Err(ApiError::validation("The cursor is not valid."))
                }
            }
        }
    };

    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    // One row more than the page says whether there is a next one, which beats
    // guessing from "the page was full".
    let mut rows = store::list_incidents(&mut scope, &filter, cursor, limit + 1)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;

    let more = rows.len() as i64 > limit;
    if more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if more {
        rows.last().map(|row| {
            Cursor {
                key: CursorKey::Timestamp(row.created_at),
                id: row.id,
            }
            .encode()
        })
    } else {
        None
    };
    Ok(IncidentPage {
        items: rows,
        next_cursor,
    })
}

/// Delete incidents older than `days` and report how many were removed.
///
/// `PolicyGlobal` because this is a destructive act over the environment's
/// evidence: an operator may tune the policy, an admin decides how long it is
/// kept. `purge` is the scheduled caller of the same window.
pub async fn purge(
    ctx: &ServiceContext,
    principal: &Principal,
    days: i64,
) -> Result<u64, ApiError> {
    require(principal, Permission::PolicyGlobal)?;
    if !(1..=3650).contains(&days) {
        return Err(ApiError::validation("days must be between 1 and 3650."));
    }
    let cutoff: DateTime<Utc> = Utc::now() - chrono::Duration::days(days);
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let removed = store::purge_before(&mut scope, cutoff)
        .await
        .map_err(ApiError::from)?;
    crate::store::postgres::audit::record(
        &mut scope,
        crate::store::postgres::audit::NewAuditEvent {
            actor_id: Some(principal.user_id),
            actor_label: &principal.display_name,
            kind: "privacy.purge",
            subject_type: Some("environment"),
            subject_id: Some(principal.environment_id),
            detail: &json!({ "days": days, "incidents": removed }),
            request_id: None,
        },
    )
    .await
    .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(removed)
}

/// Every incident that matches the filters, for a download.
///
/// `PolicyWrite` (operator): an export is a copy of the environment's evidence
/// leaving the appliance, which is more than reading a page. The cap is a
/// download, not a query language — a caller that needs more asks for a shorter
/// window, and the CSV stays a file a browser can open.
pub async fn incidents_for_export(
    ctx: &ServiceContext,
    principal: &Principal,
    query: IncidentQuery,
) -> Result<Vec<PrivacyIncident>, ApiError> {
    require(principal, Permission::PolicyWrite)?;
    let filter = incident_filter(&query)?;
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let rows = store::list_incidents(&mut scope, &filter, None, EXPORT_LIMIT)
        .await
        .map_err(ApiError::from)?;
    crate::store::postgres::audit::record(
        &mut scope,
        crate::store::postgres::audit::NewAuditEvent {
            actor_id: Some(principal.user_id),
            actor_label: &principal.display_name,
            kind: "privacy.export",
            subject_type: Some("environment"),
            subject_id: Some(principal.environment_id),
            detail: &json!({
                "sandbox_id": query.sandbox_id,
                "rows": rows.len(),
            }),
            request_id: None,
        },
    )
    .await
    .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(rows)
}

/// The counters one summary reports.
///
/// `TelemetryRead` (viewer): the summary is a count, and the console shows it
/// next to the list a viewer may already read.
pub async fn summary(
    ctx: &ServiceContext,
    principal: &Principal,
    query: IncidentQuery,
) -> Result<serde_json::Value, ApiError> {
    require(principal, Permission::TelemetryRead)?;
    let filter = incident_filter(&query)?;
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let counts = store::summary(&mut scope, filter.sandbox_id, filter.from)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    let by_detector: serde_json::Map<String, serde_json::Value> = counts
        .by_detector
        .iter()
        .map(|(detector, count)| (detector.clone(), json!(count)))
        .collect();
    Ok(json!({
        "blocked": counts.blocked,
        "replaced": counts.replaced,
        "redacted": counts.redacted,
        "forwarded": counts.forwarded,
        "would_block": counts.would_block,
        "would_replace": counts.would_replace,
        "by_detector": serde_json::Value::Object(by_detector),
        "last_at": counts.last_at,
    }))
}

/// Delete every incident older than its own scope's retention window.
///
/// Called by the hourly loop (ADR 0061) with no principal, so it walks the
/// environments and opens a system scope per tenant. The window is the effective
/// one — a sandbox with its own `retention_days` is swept at its own pace, the
/// environment default covers everything else, and the organisation baseline (or
/// the code default when there is none) is the last resort.
///
/// A tenant that cannot be swept is logged and skipped: one unreadable
/// environment must not keep every other tenant's evidence past its window.
pub async fn apply_retention(ctx: &ServiceContext) -> Result<u64, ApiError> {
    let environments: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM environments")
        .fetch_all(&ctx.pool)
        .await
        .map_err(|error| ApiError::from(crate::error::StoreError::Database(error)))?;
    let mut removed = 0u64;
    for environment_id in environments {
        let fallback_days = match privacy_org_service::org_settings(ctx, environment_id).await {
            Ok(Some(org)) => PrivacySettings::from_layer_json(&org).retention_days,
            Ok(None) => crate::domain::privacy::DEFAULT_RETENTION_DAYS,
            Err(error) => {
                tracing::warn!(
                    code = error.code.0,
                    "the organisation privacy baseline is unreadable; the code default applies"
                );
                crate::domain::privacy::DEFAULT_RETENTION_DAYS
            }
        };
        let mut scope = TenantScope::begin(&ctx.pool, environment_id)
            .await
            .map_err(ApiError::from)?;
        match store::purge_by_policy(&mut scope, fallback_days).await {
            Ok(count) => removed += count,
            Err(error) => {
                tracing::warn!(
                    environment = %environment_id,
                    error = %error,
                    "privacy retention could not sweep one environment"
                );
                continue;
            }
        }
        scope.commit().await.map_err(ApiError::from)?;
    }
    if removed > 0 {
        tracing::info!(incidents = removed, "privacy retention removed incidents");
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(mode: PrivacyMode) -> PrivacySettings {
        PrivacySettings {
            mode,
            ..PrivacySettings::strict_default()
        }
    }

    /// An allowlist that exempts nothing, which is the state of every test that
    /// is not about the allowlist.
    fn no_allowed() -> AllowedPairs {
        AllowedPairs::new()
    }

    #[test]
    fn the_mode_matrix_does_what_each_mode_promises() {
        let content = "password=hunter2 and ada@example.com";

        let off = evaluate(&policy(PrivacyMode::Off), Direction::Outbound, Some("api"), content, &no_allowed());
        assert_eq!(off.outcome.action_str(), "allowed");
        assert!(off.outcome.permitted);
        assert_eq!(off.outcome.transformed, content);
        assert!(off.incidents.is_empty());
        assert!(off.outcome.decisions.is_empty());

        let observe = evaluate(
            &policy(PrivacyMode::Observe),
            Direction::Outbound,
            Some("api"),
            content,
            &no_allowed(),
        );
        assert_eq!(observe.outcome.action_str(), "allowed");
        assert!(observe.outcome.permitted);
        assert_eq!(observe.outcome.transformed, content);
        assert_eq!(observe.incidents.len(), 2);
        for incident in &observe.incidents {
            assert_eq!(incident.action, IncidentAction::Allowed);
        }
        assert!(observe.delivered, "observe records the pass-through");
        // Observe records what the policy *would* have done: the configured
        // action is the block that was waived, not the allowed that happened.
        let credential = observe
            .incidents
            .iter()
            .find(|incident| incident.detector == Detector::Credentials)
            .expect("the password is a finding");
        assert_eq!(credential.configured_action, Action::Block);
        assert_eq!(credential.action, IncidentAction::Allowed);
        assert!(!credential.replacement.is_empty());

        let review = evaluate(
            &policy(PrivacyMode::Review),
            Direction::Outbound,
            Some("api"),
            content,
            &no_allowed(),
        );
        assert_eq!(review.outcome.action_str(), "replaced");
        assert!(review.outcome.permitted, "review never refuses");
        assert!(!review.outcome.transformed.contains("hunter2"));
        assert!(!review.outcome.transformed.contains("ada@example.com"));
        assert_eq!(review.incidents.len(), 2);
        for incident in &review.incidents {
            assert_ne!(incident.action, IncidentAction::Blocked);
        }
        assert!(review.delivered);

        let strict = evaluate(
            &policy(PrivacyMode::Strict),
            Direction::Outbound,
            Some("api"),
            content,
            &no_allowed(),
        );
        assert_eq!(strict.outcome.action_str(), "blocked");
        assert!(!strict.outcome.permitted);
        assert!(!strict.outcome.transformed.contains("hunter2"));
        assert!(!strict.outcome.transformed.contains("ada@example.com"));
        assert!(
            strict
                .incidents
                .iter()
                .any(|incident| incident.action == IncidentAction::Blocked),
            "a credential blocks in strict mode"
        );
        assert!(
            !strict.delivered,
            "a blocked request delivered nothing"
        );
    }

    #[test]
    fn strict_without_the_egress_gate_still_redacts_but_does_not_refuse() {
        let mut settings = policy(PrivacyMode::Strict);
        settings.block_cloud_egress = false;
        let evaluation = evaluate(&settings, Direction::Outbound, Some("api"), "password=hunter2", &no_allowed());
        assert!(evaluation.outcome.permitted);
        assert_eq!(evaluation.outcome.action_str(), "replaced");
        assert!(!evaluation.outcome.transformed.contains("hunter2"));
        assert_eq!(evaluation.incidents.len(), 1);
        assert_eq!(evaluation.incidents[0].action, IncidentAction::Replaced);
    }

    #[test]
    fn a_detector_set_that_is_empty_runs_every_detector() {
        let settings = PrivacySettings {
            detectors: Vec::new(),
            ..PrivacySettings::strict_default()
        };
        let evaluation = evaluate(&settings, Direction::Inbound, None, "ada@example.com", &no_allowed());
        assert_eq!(evaluation.incidents.len(), 1);
    }

    #[test]
    fn only_the_configured_detectors_run() {
        let settings = PrivacySettings {
            detectors: vec![Detector::IpAddresses],
            ..PrivacySettings::strict_default()
        };
        let evaluation = evaluate(
            &settings,
            Direction::Outbound,
            None,
            "ada@example.com from 10.20.30.40",
            &no_allowed(),
        );
        assert_eq!(evaluation.incidents.len(), 1);
        assert_eq!(evaluation.incidents[0].detector, Detector::IpAddresses);
    }

    #[test]
    fn each_detector_finds_its_own_format() {
        let cases: [(&str, Detector, &str); 11] = [
            ("mail ada@example.com now", Detector::EmailAddresses, "ada@example.com"),
            ("host 10.20.30.40", Detector::IpAddresses, "10.20.30.40"),
            ("iban DE89370400440532013000", Detector::Iban, "DE89370400440532013000"),
            ("card 4111 1111 1111 1111", Detector::CreditCards, "4111 1111 1111 1111"),
            (
                "key sk-live-0123456789abcdef",
                Detector::ApiKeys,
                "sk-live-0123456789abcdef",
            ),
            ("password=hunter2", Detector::Credentials, "hunter2"),
            ("reach api.example.com", Detector::Hostnames, "api.example.com"),
            ("call +49 30 1234567", Detector::PhoneNumbers, "+49 30 1234567"),
            ("from Ada Lovelace", Detector::PersonNames, "Ada Lovelace"),
            ("total $1,240.00", Detector::FinancialData, "$1,240.00"),
            (
                "steuer-id 65929970489 on file",
                Detector::NationalIds,
                "65929970489",
            ),
        ];

        for (text, detector, expected) in cases {
            let findings = detect(text, &Detector::ALL);
            assert!(
                findings
                    .iter()
                    .any(|finding| finding.detector == detector && finding.value == expected),
                "{text} should yield {expected} as {}: {findings:?}",
                detector.as_str()
            );
        }
    }

    #[test]
    fn the_steuer_id_check_digit_is_iso_7064_mod_11_10() {
        // Two published examples of the real format.
        assert!(steuer_id_ok(b"65929970489"));
        assert!(steuer_id_ok(b"86095742719"));
        // One digit off is not a tax id.
        assert!(!steuer_id_ok(b"65929970488"));
        assert!(!steuer_id_ok(b"86095742710"));
        // A leading zero cannot start a tax id, and ten or twelve digits are
        // not one either.
        assert!(!steuer_id_ok(b"02476291358"));
        assert!(!steuer_id_ok(b"6592997048"));
        assert!(!steuer_id_ok(b"659299704890"));
    }

    #[test]
    fn the_ahv_check_digit_is_ean_13() {
        assert!(ean13_ok(b"7561234567897"));
        assert!(!ean13_ok(b"7561234567898"));
        assert!(ahv_ok(b"7561234567897"));
        // The prefix is part of the format, so a valid EAN with another prefix
        // is not an AHV number.
        assert!(!ahv_ok(b"7571234567897"));
        let spotted = detect("ahv 756.1234.5678.97", &[Detector::NationalIds]);
        assert_eq!(spotted.len(), 1);
        assert_eq!(spotted[0].value, "756.1234.5678.97");
        assert!(detect("ahv 756.1234.5678.98", &[Detector::NationalIds]).is_empty());
    }

    #[test]
    fn an_ssn_shape_needs_a_range_the_ssa_ever_issued() {
        let found = detect("ssn 123-45-6789", &[Detector::NationalIds]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value, "123-45-6789");
        // 000, 666 and 9xx areas, group 00 and serial 0000 are never assigned.
        assert!(detect("ssn 000-45-6789", &[Detector::NationalIds]).is_empty());
        assert!(detect("ssn 666-45-6789", &[Detector::NationalIds]).is_empty());
        assert!(detect("ssn 912-45-6789", &[Detector::NationalIds]).is_empty());
        assert!(detect("ssn 123-00-6789", &[Detector::NationalIds]).is_empty());
        assert!(detect("ssn 123-45-0000", &[Detector::NationalIds]).is_empty());
    }

    #[test]
    fn the_austrian_check_digit_is_weighted_modulo_eleven() {
        assert!(austrian_sv_ok(b"2468013579"));
        assert!(!austrian_sv_ok(b"2468013578"));
        // A remainder of ten has no check digit, so no such number exists.
        assert!(!austrian_sv_ok(b"1234567890"));
    }

    #[test]
    fn a_national_id_does_not_also_become_a_phone_number() {
        // The SSN is claimed by its own detector first: two incidents for one
        // number would double the evidence.
        let findings = detect("ssn 123-45-6789", &Detector::ALL);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].detector, Detector::NationalIds);
        // A long digit run is neither.
        assert!(detect(
            "order 1234567890123456789 shipped",
            &[Detector::NationalIds, Detector::PhoneNumbers]
        )
        .is_empty());
    }

    #[test]
    fn an_allowlisted_value_is_neither_rewritten_nor_recorded() {
        let token = fingerprint("ada@example.com");
        let mut allowed = AllowedPairs::new();
        allowed.insert(("email_addresses".to_string(), token));
        let evaluation = evaluate(
            &policy(PrivacyMode::Strict),
            Direction::Outbound,
            Some("api"),
            "mail ada@example.com now",
            &allowed,
        );
        assert!(evaluation.outcome.permitted);
        assert_eq!(evaluation.outcome.transformed, "mail ada@example.com now");
        assert!(evaluation.incidents.is_empty(), "no row for an allowed value");

        // The pair is (detector, fingerprint): the same fingerprint under
        // another detector is still a finding.
        let mut other = AllowedPairs::new();
        other.insert(("person_names".to_string(), fingerprint("ada@example.com")));
        let evaluation = evaluate(
            &policy(PrivacyMode::Strict),
            Direction::Outbound,
            Some("api"),
            "mail ada@example.com now",
            &other,
        );
        assert_eq!(evaluation.incidents.len(), 1);
    }

    #[test]
    fn a_checksum_keeps_the_near_misses_out() {
        let iban = detect("iban DE00370400440532013000", &[Detector::Iban]);
        assert!(iban.is_empty(), "a wrong IBAN check digit is not an IBAN");

        let card = detect("card 4111111111111112", &[Detector::CreditCards]);
        assert!(card.is_empty(), "a number that fails Luhn is not a card");

        let card = detect("card 4111 1111 1111 1111", &[Detector::CreditCards]);
        assert_eq!(card.len(), 1);
    }

    #[test]
    fn a_bare_digit_run_is_not_a_phone_number() {
        assert!(detect("order 1234567890 shipped", &[Detector::PhoneNumbers]).is_empty());
        assert_eq!(detect("call 030-1234567", &[Detector::PhoneNumbers]).len(), 1);
    }

    #[test]
    fn a_file_name_is_not_a_hostname() {
        assert!(detect("see notes.md and report.txt", &[Detector::Hostnames]).is_empty());
        assert_eq!(detect("see build.example.net now", &[Detector::Hostnames]).len(), 1);
    }

    #[test]
    fn one_value_is_reported_once() {
        let findings = detect("ada@example.com and ada@example.com", &[Detector::EmailAddresses]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].value, "ada@example.com");
    }

    #[test]
    fn a_fingerprint_is_sha256_hex_of_the_value() {
        let first = fingerprint("hunter2");
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|character| character.is_ascii_hexdigit()));
        assert_eq!(first, fingerprint("hunter2"));
        assert_ne!(first, fingerprint("hunter3"));
        // A known digest, so the function cannot silently change its input.
        assert_eq!(
            fingerprint("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_finding_view_never_carries_the_value() {
        let secret = "sk-live-0123456789abcdef";
        let evaluation = evaluate(
            &policy(PrivacyMode::Strict),
            Direction::Outbound,
            Some("api.provider.example"),
            &format!("key {secret}"),
            &no_allowed(),
        );
        let result = view(evaluation, &policy(PrivacyMode::Strict));
        assert_eq!(result.findings.len(), 1);
        assert_eq!(result.findings[0].detector, "api_keys");
        assert_eq!(result.findings[0].action, "blocked");
        assert!(!result.findings[0].masked_value.contains(secret));
        assert!(!result.transformed_content.contains(secret));
        assert_eq!(result.action, "blocked");
        assert!(!result.permitted);
    }

    #[test]
    fn cloud_delivery_follows_the_mode_and_the_direction() {
        assert!(!cloud_delivery(
            PrivacyMode::Strict,
            Direction::Outbound,
            Some("api"),
            true
        ));
        assert!(cloud_delivery(
            PrivacyMode::Observe,
            Direction::Inbound,
            None,
            false
        ));
        assert!(cloud_delivery(
            PrivacyMode::Review,
            Direction::Outbound,
            Some("api"),
            false
        ));
        assert!(!cloud_delivery(
            PrivacyMode::Review,
            Direction::Inbound,
            Some("api"),
            false
        ));
        assert!(!cloud_delivery(
            PrivacyMode::Strict,
            Direction::Outbound,
            None,
            false
        ));
        assert!(!cloud_delivery(
            PrivacyMode::Off,
            Direction::Outbound,
            Some("api"),
            false
        ));
    }

    #[test]
    fn a_direction_parses_its_own_spelling() {
        assert_eq!(Direction::parse("inbound"), Some(Direction::Inbound));
        assert_eq!(Direction::parse("outbound"), Some(Direction::Outbound));
        assert_eq!(Direction::parse("sideways"), None);
        assert_eq!(Direction::Outbound.as_str(), "outbound");
    }
}
