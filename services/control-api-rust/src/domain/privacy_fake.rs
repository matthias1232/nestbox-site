//! Fake values that "replace" puts into the text before it reaches the model.
//!
//! The value is derived from the found text's fingerprint, so the same e-mail or
//! name always becomes the same fake one, and the agent still recognises it per row.
//! Pure: no I/O and no random generator crate — every bit comes out of the
//! fingerprint, so two calls with the same arguments agree across restarts and
//! across API instances, and a conversation stays readable.
//!
//! The format is kept because the point of a replacement is that the work goes
//! on: a fake phone number still reads as a phone number and a fake card number
//! still passes Luhn, so a form, a tool or a size check in the sandbox does not
//! refuse the request. A fake identity document is the deliberate exception: it
//! carries a broken check digit so it can never collide with a real one.
//!
//! Secrets are never fabricated, only marked. A plausible-looking API key is a
//! leak waiting to be copied, so [`fake_for`] answers those with a marker.

/// How many leading hex characters of a fingerprint seed the generator.
const SEED_CHARS: usize = 16;

/// The first names a fake person is drawn from.
///
/// Generic on purpose: a replacement should read as a name without pointing at
/// anybody in particular. ASCII only, so the e-mail built from it stays plain.
const FIRST_NAMES: [&str; 40] = [
    "Alex", "Ari", "Bo", "Charlie", "Clem", "Dana", "Devin", "Eli", "Ellis", "Elia", "Frankie",
    "Fynn", "Gerd", "Hilal", "Ines", "Jamie", "Jona", "Jule", "Kai", "Kim", "Lian", "Lou", "Luca",
    "Marlin", "Mika", "Mo", "Nael", "Nika", "Nils", "Noa", "Ole", "Quinn", "Robin", "Rune", "Sam",
    "Sasha", "Tami", "Toni", "Uli", "Vic",
];

/// The last names a fake person is drawn from, in the same spirit as the first.
const LAST_NAMES: [&str; 40] = [
    "Berger", "Wagner", "Keller", "Fischer", "Neumann", "Sommer", "Hartmann", "Vogel", "Brandt",
    "Kruger", "Lindner", "Schuster", "Baumann", "Franke", "Otto", "Lange", "Wolf", "Seidel",
    "Kraus", "Huber", "Steiner", "Reuter", "Arnold", "Beck", "Dietz", "Engel", "Fuchs", "Graf",
    "Hahn", "Jansen", "Kohl", "Lorenz", "Metz", "Nagel", "Peters", "Roth", "Sauer", "Thiel",
    "Ulrich", "Weiss",
];

/// The replacement for one finding. Secrets are never faked, only marked.
///
/// The answer is a pure function of `(detector, fingerprint, original)`: the
/// detector picks the shape, the fingerprint the values, and the original only
/// what the shape must imitate (word count, separators, label count, length).
pub fn fake_for(detector: &str, fingerprint: &str, original: &str) -> String {
    let mut rng = Rng::new(seed(fingerprint));
    match detector.trim().to_ascii_lowercase().as_str() {
        "person_names" => fake_person(&mut rng, original),
        "email_addresses" => fake_email(&mut rng),
        "ip_addresses" => fake_ip(&mut rng, original),
        "hostnames" => fake_hostname(&mut rng, original),
        "phone_numbers" => fake_phone(&mut rng, original),
        "iban" => fake_iban(&mut rng),
        "credit_cards" => fake_card(&mut rng, original),
        "financial_data" => fake_number(&mut rng, original),
        "national_ids" => fake_national_id(&mut rng, original),
        // Credentials, API keys, and everything this list does not know: mark
        // the value. An unknown detector is treated like a secret, because
        // inventing a value for a class we do not understand could let it pass
        // as if it had been handled.
        _ => redacted(detector),
    }
}

/// Mark a value that must never be fabricated.
///
/// The shape `[REDACTED-<DETECTOR>]` names the reason, so an operator reading a
/// transcript knows what was removed without seeing it.
fn redacted(detector: &str) -> String {
    let key = detector.trim().to_ascii_uppercase();
    if key.is_empty() {
        "[REDACTED]".to_string()
    } else {
        format!("[REDACTED-{key}]")
    }
}

/// Read the seed out of a fingerprint: its first 16 hex characters.
///
/// Non-hex characters are skipped and a short fingerprint yields zero, which
/// [`Rng::new`] turns into its fixed starting value. A caller therefore cannot
/// make this function panic with an unexpected fingerprint.
fn seed(fingerprint: &str) -> u64 {
    let digits: String = fingerprint
        .chars()
        .filter(|character| character.is_ascii_hexdigit())
        .take(SEED_CHARS)
        .collect();
    u64::from_str_radix(&digits, 16).unwrap_or(0)
}

/// A tiny xorshift generator: one `u64` of state, no crate and no clock.
struct Rng {
    /// The current generator state; it is the whole generator.
    state: u64,
}

impl Rng {
    /// Start from a seed. Zero is a fixed point of xorshift, so a zero seed
    /// becomes the usual golden-ratio constant and the stream keeps moving.
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// The next 64 bits (xorshift64, shifts 13, 7 and 17).
    fn next(&mut self) -> u64 {
        let mut state = self.state;
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        self.state = state;
        state
    }

    /// A value in `0..bound`, and zero when there is no range to choose from.
    fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 { 0 } else { self.next() % bound }
    }

    /// One decimal digit.
    fn digit(&mut self) -> u8 {
        (self.next() % 10) as u8
    }

    /// `len` lowercase hex characters.
    fn hex(&mut self, len: usize) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let bits = self.next();
        let mut out = String::with_capacity(len);
        for index in 0..len {
            let shift = (index % SEED_CHARS) * 4;
            out.push(HEX[((bits >> shift) & 0xf) as usize] as char);
        }
        out
    }
}

/// One entry of a fixed list, chosen by the seed.
fn pick(rng: &mut Rng, list: &'static [&'static str]) -> &'static str {
    list[rng.below(list.len() as u64) as usize]
}

/// A fake person, with as many words as the original.
///
/// A one-word value (a first name in a chat) stays one word, so the sentence
/// around it still reads the same.
fn fake_person(rng: &mut Rng, original: &str) -> String {
    let first = pick(rng, &FIRST_NAMES);
    let name = if original.split_whitespace().count() <= 1 {
        first.to_string()
    } else {
        format!("{first} {}", pick(rng, &LAST_NAMES))
    };
    match_case(original, name)
}

/// Copy the original's shouting or whispering, so a lower-case log stays
/// lower-case and a heading stays upper-case.
fn match_case(original: &str, value: String) -> String {
    let mut seen = false;
    let mut all_upper = true;
    let mut all_lower = true;
    for character in original.chars().filter(|character| character.is_alphabetic()) {
        seen = true;
        all_upper &= character.is_uppercase();
        all_lower &= character.is_lowercase();
    }
    if seen && all_upper {
        value.to_uppercase()
    } else if seen && all_lower {
        value.to_lowercase()
    } else {
        value
    }
}

/// A fake address in the reserved `example.org` domain.
///
/// The domain is reserved by RFC 2606, so a fake address can never reach a real
/// mailbox even if somebody copies it out of a transcript.
fn fake_email(rng: &mut Rng) -> String {
    let first = pick(rng, &FIRST_NAMES).to_ascii_lowercase();
    let last = pick(rng, &LAST_NAMES).to_ascii_lowercase();
    format!("{first}.{last}@example.org")
}

/// A fake address inside the documentation ranges: TEST-NET-1 for IPv4 and the
/// `2001:db8::/32` prefix for IPv6. Nothing real answers there.
fn fake_ip(rng: &mut Rng, original: &str) -> String {
    if original.contains(':') {
        format!("2001:db8::{:x}", 1 + rng.below(0xfffe))
    } else {
        format!("192.0.2.{}", 1 + rng.below(254))
    }
}

/// A fake host name in `example.internal`, with as many labels as the original.
///
/// A bare host (`api`) and a two-label name (`api.example`) become the usual
/// three labels; anything longer keeps its depth, because a tool that parses the
/// name might care about it.
fn fake_hostname(rng: &mut Rng, original: &str) -> String {
    let labels = original
        .split('.')
        .filter(|label| !label.trim().is_empty())
        .count()
        .max(3);
    let mut parts = vec![format!("host-{}", rng.hex(6))];
    for _ in 0..labels - 3 {
        parts.push(format!("svc-{}", rng.hex(2)));
    }
    parts.push("example.internal".to_string());
    parts.join(".")
}

/// Keep the shape of a phone number and replace every digit behind the country
/// code with `555` and seed digits.
///
/// The leading `+` and the country code stay, because they say which country the
/// number claims to be in and a fake must not claim another. The separators stay
/// too, so the value keeps the original's length and grouping.
fn fake_phone(rng: &mut Rng, original: &str) -> String {
    let characters: Vec<char> = original.chars().collect();
    let total = characters.iter().filter(|c| c.is_ascii_digit()).count();
    let mut replacement = vec![5u8, 5, 5];
    while replacement.len() < total {
        replacement.push(rng.digit());
    }
    let mut out = String::with_capacity(original.len());
    let mut index = 0;
    if characters.first() == Some(&'+') {
        out.push('+');
        index = 1;
        // One digit for North America, two everywhere else: the usual cut.
        let country_code = if characters.get(1) == Some(&'1') { 1 } else { 2 };
        let mut kept = 0;
        while index < characters.len()
            && kept < country_code
            && characters[index].is_ascii_digit()
        {
            out.push(characters[index]);
            index += 1;
            kept += 1;
        }
    }
    let mut next = 0;
    for character in &characters[index..] {
        if character.is_ascii_digit() {
            if let Some(digit) = replacement.get(next) {
                out.push((b'0' + digit) as char);
            }
            next += 1;
        } else {
            out.push(*character);
        }
    }
    out
}

/// A German IBAN of 22 characters: `DE`, valid check digits, the bank code
/// `0000` and seed digits.
///
/// The check digits are computed properly, so a receiving form or a validation
/// step in the sandbox accepts the value instead of refusing the request.
fn fake_iban(rng: &mut Rng) -> String {
    /// A German IBAN is always 22 characters: two country, two check, 18 BBAN.
    const LENGTH: usize = 22;
    let mut bban = String::from("0000");
    while bban.len() < LENGTH - 4 {
        bban.push((b'0' + rng.digit()) as char);
    }
    let check = iban_check_digits(&bban);
    format!("DE{check:02}{bban}")
}

/// The two check digits of a German IBAN.
///
/// ISO 13616 moves the country code behind the BBAN and reads `D` as 13 and `E`
/// as 14, with two zeros where the check digits go; the check is `98` minus the
/// remainder of that number modulo 97.
fn iban_check_digits(bban: &str) -> u8 {
    let mut remainder = 0u32;
    for byte in bban.bytes().chain(b"131400".iter().copied()) {
        // Every byte here is an ASCII digit; a stray one is treated as zero
        // rather than panicking on the subtraction.
        let value = u32::from(byte).saturating_sub(u32::from(b'0'));
        remainder = (remainder * 10 + value) % 97;
    }
    (98 - remainder) as u8
}

/// A card number in the `4000 00` test range that passes Luhn, with the
/// original's grouping.
///
/// The separators are copied from the original at their positions, so a `-`
/// grouped number stays dash-grouped and a plain number stays plain.
fn fake_card(rng: &mut Rng, original: &str) -> String {
    let present = original.chars().filter(|c| c.is_ascii_digit()).count();
    // A card number has 13 to 19 digits; anything shorter is not one, so its
    // fake gets the 16 digits of the test range.
    let total = if present < 13 { 16 } else { present };
    let mut payload = vec![4u8, 0, 0, 0, 0, 0];
    while payload.len() + 1 < total {
        payload.push(rng.digit());
    }
    payload.push(luhn_check_digit(&payload));

    let mut out = String::with_capacity(original.len());
    let mut next = 0;
    for character in original.chars() {
        if character.is_ascii_digit() {
            if let Some(digit) = payload.get(next) {
                out.push((b'0' + digit) as char);
            }
            next += 1;
        } else {
            out.push(character);
        }
    }
    // A shorter original had fewer slots than the fake needs; the rest follows.
    while next < payload.len() {
        out.push((b'0' + payload[next]) as char);
        next += 1;
    }
    out
}

/// Whether a digit string satisfies the Luhn check.
fn luhn_valid(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (index, digit) in digits.iter().rev().enumerate() {
        let mut value = u32::from(*digit);
        if index % 2 == 1 {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
    }
    sum % 10 == 0
}

/// The last digit that makes a card-like number pass Luhn.
///
/// The check digit takes the undoubled rightmost place, so the payload's
/// rightmost digit is the first doubled one.
fn luhn_check_digit(payload: &[u8]) -> u8 {
    let mut sum = 0u32;
    for (index, digit) in payload.iter().rev().enumerate() {
        let mut value = u32::from(*digit);
        if index % 2 == 0 {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
    }
    ((10 - (sum % 10)) % 10) as u8
}

/// Keep the format of a number — separators, decimals, currency sign — and
/// change every digit.
///
/// Each new digit is offset from the original, so a fake amount never reads as
/// the original by accident, and a leading zero stays a leading zero.
fn fake_number(rng: &mut Rng, original: &str) -> String {
    let mut out = String::with_capacity(original.len());
    let mut seen_digit = false;
    for character in original.chars() {
        match character.to_digit(10) {
            Some(value) => {
                let value = value as u8;
                // Offset in 1..=8, so the digit always differs from the original.
                let mut digit = (value + 1 + rng.below(8) as u8) % 10;
                // A number that does not start with zero keeps a non-zero start.
                if !seen_digit && value != 0 && digit == 0 {
                    digit = 9;
                }
                seen_digit = true;
                out.push((b'0' + digit) as char);
            }
            None => out.push(character),
        }
    }
    out
}

/// A placeholder identity number: the original's separators, seed digits, and a
/// deliberately broken check digit.
///
/// The last digit is chosen so that the whole number fails Luhn. A fake identity
/// document must never pass for a real one, because a real number in a cloud
/// transcript is a leak, not a replacement.
fn fake_national_id(rng: &mut Rng, original: &str) -> String {
    let count = original.chars().filter(|c| c.is_ascii_digit()).count();
    let mut digits: Vec<u8> = (0..count).map(|_| rng.digit()).collect();
    if let Some(last) = count.checked_sub(1) {
        // Try the seed digit first, then walk on until the check fails.
        for offset in 0..10u8 {
            digits[last] = (digits[last] + offset) % 10;
            if !luhn_valid(&digits) {
                break;
            }
        }
    }
    let mut out = String::with_capacity(original.len());
    let mut next = 0;
    for character in original.chars() {
        if character.is_ascii_digit() {
            if let Some(digit) = digits.get(next) {
                out.push((b'0' + digit) as char);
            }
            next += 1;
        } else {
            out.push(character);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const FP_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    /// Every detector a fake value exists for.
    const FAKING: [&str; 9] = [
        "person_names",
        "email_addresses",
        "ip_addresses",
        "hostnames",
        "phone_numbers",
        "iban",
        "credit_cards",
        "financial_data",
        "national_ids",
    ];

    #[test]
    fn secrets_are_never_faked() {
        assert_eq!(
            fake_for("credentials", "", "pw"),
            "[REDACTED-CREDENTIALS]"
        );
        assert_eq!(
            fake_for("api_keys", FP_A, "sk-live-1234567890"),
            "[REDACTED-API_KEYS]"
        );
    }

    #[test]
    fn an_unknown_detector_is_marked_like_a_secret() {
        assert_eq!(fake_for("mystery", FP_A, "x"), "[REDACTED-MYSTERY]");
    }

    /// A value that exercises shapes: a name, a phone number, a card number.
    const SAMPLE: &str = "Kim Vogel, +49 170 1234567, 4111 1111 1111 1111";

    #[test]
    fn the_same_fingerprint_gives_the_same_value() {
        for detector in FAKING {
            let first = fake_for(detector, FP_A, SAMPLE);
            let second = fake_for(detector, FP_A, SAMPLE);
            assert_eq!(first, second, "{detector} is not stable");
        }
    }

    #[test]
    fn different_fingerprints_give_different_names_and_addresses() {
        assert_ne!(
            fake_for("person_names", FP_A, "Kim Vogel"),
            fake_for("person_names", FP_B, "Kim Vogel")
        );
        assert_ne!(
            fake_for("email_addresses", FP_A, "kim.vogel@corp.example"),
            fake_for("email_addresses", FP_B, "kim.vogel@corp.example")
        );
    }

    #[test]
    fn a_name_keeps_its_word_count_and_case() {
        let one = fake_for("person_names", FP_A, "Berger");
        assert!(!one.contains(' '), "{one}");

        let two = fake_for("person_names", FP_A, "Kim Vogel");
        assert_eq!(two.split_whitespace().count(), 2, "{two}");

        let loud = fake_for("person_names", FP_B, "KIM VOGEL");
        assert_eq!(loud, loud.to_uppercase(), "{loud}");

        let quiet = fake_for("person_names", FP_A, "kim vogel");
        assert_eq!(quiet, quiet.to_lowercase(), "{quiet}");
    }

    #[test]
    fn an_email_uses_the_reserved_domain() {
        let value = fake_for("email_addresses", FP_A, "kim.vogel@corp.example");
        assert!(value.ends_with("@example.org"), "{value}");
        assert_eq!(value, value.to_lowercase(), "{value}");
    }

    #[test]
    fn an_ipv4_stays_in_the_documentation_range() {
        for fingerprint in [FP_A, FP_B, "1", "abcdef"] {
            let value = fake_for("ip_addresses", fingerprint, "10.0.0.7");
            let parts: Vec<&str> = value.split('.').collect();
            assert_eq!(parts.len(), 4, "{value}");
            assert_eq!(&parts[0..3], ["192", "0", "2"], "{value}");
            let last: u16 = parts[3].parse().unwrap();
            assert!((1..=254).contains(&last), "{value}");
        }
    }

    #[test]
    fn an_ipv6_stays_in_the_documentation_prefix() {
        let value = fake_for("ip_addresses", FP_A, "2001:4860:4860::8888");
        assert!(value.starts_with("2001:db8::"), "{value}");
    }

    #[test]
    fn a_hostname_keeps_the_number_of_labels() {
        let short = fake_for("hostnames", FP_A, "api.example.com");
        assert_eq!(short.split('.').count(), 3, "{short}");
        assert!(short.starts_with("host-"), "{short}");
        assert!(short.ends_with(".example.internal"), "{short}");

        let long = fake_for("hostnames", FP_A, "a.b.c.example.co.uk");
        assert_eq!(long.split('.').count(), 6, "{long}");
    }

    #[test]
    fn a_phone_keeps_its_country_code_and_length() {
        let original = "+49 170 1234567";
        let value = fake_for("phone_numbers", FP_A, original);
        assert!(value.starts_with("+49 "), "{value}");
        assert_eq!(value.len(), original.len(), "{value}");
        assert!(value.contains("555"), "{value}");
    }

    #[test]
    fn a_phone_without_a_country_code_starts_with_the_555_prefix() {
        let value = fake_for("phone_numbers", FP_A, "0170 1234567");
        assert!(value.starts_with("555"), "{value}");
        assert_eq!(value.len(), "0170 1234567".len(), "{value}");
    }

    #[test]
    fn a_fake_iban_passes_the_mod_97_check() {
        let value = fake_for("iban", FP_A, "DE89370400440532013000");
        assert_eq!(value.len(), 22, "{value}");
        assert!(value.starts_with("DE"), "{value}");
        assert!(value[4..].starts_with("0000"), "{value}");
        // Rearranged the way ISO 13616 checks it: BBAN, then DE as 1314, then
        // the two check digits.
        let rearranged = format!("{}1314{}", &value[4..], &value[2..4]);
        let mut remainder = 0u32;
        for byte in rearranged.bytes() {
            let digit = u32::from(byte).saturating_sub(u32::from(b'0'));
            remainder = (remainder * 10 + digit) % 97;
        }
        assert_eq!(remainder, 1, "{value} is not a valid IBAN");
    }

    #[test]
    fn a_fake_card_passes_luhn_and_starts_in_the_test_range() {
        let original = "4111 1111 1111 1111";
        let value = fake_for("credit_cards", FP_A, original);
        assert!(value.starts_with("4000 00"), "{value}");
        assert_eq!(value.len(), original.len(), "{value}");

        let digits: Vec<u8> = value
            .chars()
            .filter(|c| c.is_ascii_digit())
            .map(|c| c as u8 - b'0')
            .collect();
        assert_eq!(digits.len(), 16, "{value}");
        assert!(luhn_valid(&digits), "{value} fails Luhn");
    }

    #[test]
    fn a_card_keeps_a_dash_grouping() {
        let original = "4111-1111-1111-1111";
        let value = fake_for("credit_cards", FP_A, original);
        assert_eq!(value.matches('-').count(), 3, "{value}");
        assert_eq!(value.len(), original.len(), "{value}");
    }

    #[test]
    fn a_number_keeps_its_separators_and_changes_every_digit() {
        let original = "€1,234.56";
        let value = fake_for("financial_data", FP_A, original);
        assert_eq!(value.len(), original.len(), "{value}");
        assert!(value.starts_with('€'), "{value}");
        assert!(value.contains('.'), "{value}");
        assert!(value.contains(','), "{value}");
        assert_ne!(value, original);
        for (before, after) in original.chars().zip(value.chars()) {
            assert_eq!(before.is_ascii_digit(), after.is_ascii_digit(), "{value}");
            if before.is_ascii_digit() {
                assert_ne!(before, after, "{value} repeats a digit");
            }
        }
    }

    #[test]
    fn a_national_id_keeps_its_layout_and_fails_the_check() {
        let original = "123-45-6789";
        let value = fake_for("national_ids", FP_A, original);
        assert_eq!(value.len(), original.len(), "{value}");
        assert_eq!(value.matches('-').count(), 2, "{value}");

        let digits: Vec<u8> = value
            .chars()
            .filter(|c| c.is_ascii_digit())
            .map(|c| c as u8 - b'0')
            .collect();
        assert_eq!(digits.len(), 9, "{value}");
        assert!(!luhn_valid(&digits), "{value} must not look issued");
        assert_eq!(value, fake_for("national_ids", FP_A, original));
    }

    #[test]
    fn a_short_or_junk_fingerprint_still_gives_a_value() {
        for fingerprint in ["", "zzz", "0", "0123456789abcdef-not-hex"] {
            for detector in FAKING {
                assert!(
                    !fake_for(detector, fingerprint, "Kim Vogel").is_empty(),
                    "{detector} with fingerprint {fingerprint:?}"
                );
            }
        }
    }
}
