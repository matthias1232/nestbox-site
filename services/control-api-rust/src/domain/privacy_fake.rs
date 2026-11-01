//! Fake values that "replace" puts into the text before it reaches the model.
//!
//! The value is derived from the found text's fingerprint, so the same e-mail or
//! name always becomes the same fake one, and the agent still recognises it per row.
//! Pure: no I/O, no rand crate. Filled by package P02.

/// The replacement for one finding. Secrets are never faked, only marked.
pub fn fake_for(detector: &str, fingerprint: &str, original: &str) -> String {
    let _ = (detector, fingerprint, original);
    "<REDACTED>".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_never_faked() {
        // The exact spelling is this module's to choose (`[REDACTED-<DETECTOR>]`
        // per its own documentation); what must hold for every caller is that
        // a secret is marked and never invented.
        let marked = fake_for("credentials", "", "pw");
        assert!(marked.contains("REDACTED"), "{marked}");
        assert!(!marked.contains("pw"), "{marked}");
    }
}
