//! Secret detection on what memory would keep: values, never words. gitleaks' rules ([`gitleaks`]) find keys and
//! tokens; [`personal`] adds what gitleaks, built for code, doesn't look for: a password given in prose, a card
//! number that passes Luhn, a Taiwan national ID that passes its checksum. "Password reset flow uses argon2id" or "API key
//! renewal is due" mention a secret and hold none, so they pass.

use regex::Regex;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

mod gitleaks;
mod personal;

/// What a line [`mask`] took out reads as.
const MASKED: &str = "[withheld]";

/// What `text` holds that looks like a secret, named for the one who wrote it (`github-pat`, `password`), never the
/// value; `None` when nothing does.
pub fn find(text: &str) -> Option<&'static str> {
    gitleaks::find(text).or_else(|| personal::findings(text).first().map(|(kind, _)| *kind))
}

/// A secret value `after` holds more often than `before` did, so a change brought it in or made it whole, even one
/// whose new lines hold none alone (a key block written header first, then body and footer, or a block's body
/// swapped). A value the file already held doesn't count again, even when the change only made a rule see it (a
/// commit hash a new word such as "Sourcegraph" turns into a token): it was in memory before.
pub fn added(before: Option<&str>, after: &str) -> Option<&'static str> {
    let all = |text: &str| {
        let mut found = gitleaks::findings(text);
        found.extend(personal::findings(text));
        found
    };
    let held = before.map(all).unwrap_or_default();
    let found = all(after);
    let times = |list: &[(&str, String)], value: &str| list.iter().filter(|(_, v)| v == value).count();
    found.iter().find_map(|(kind, value)| {
        let before_times = times(&held, value).max(before.map_or(0, |text| text.matches(value.as_str()).count()));
        (times(&found, value) > before_times).then_some(*kind)
    })
}

/// `text` with each line that holds a key, a token or a password replaced by `[withheld]`, a key block as one: for a log
/// that is kept whole, where a secret is no reason to drop the rest. A card or national ID number stays: one timestamp
/// in ten passes a card's checksum, and a log is full of them.
pub fn mask(text: &str) -> Cow<'_, str> {
    let [masked] = mask_parts([(text, 0..text.len())]);
    masked
}

/// A part of each text as [`mask`] leaves it: a secret that only begins or ends in the part is seen by what is around
/// it, as half of one is none any rule knows, and one that a single text names is hidden in all.
pub fn mask_parts<const N: usize>(parts: [(&str, Range<usize>); N]) -> [Cow<'_, str>; N] {
    // Each once, however many lines of a log repeat it.
    let secrets: BTreeSet<String> = parts.iter().flat_map(|(text, _)| values(text)).collect();
    parts.map(|(text, part)| hide(text, part, &secrets))
}

/// The keys, tokens and passwords in `text`.
fn values(text: &str) -> impl Iterator<Item = String> {
    let keys = gitleaks::findings(text).into_iter().map(|(_, value)| value);
    let passwords = personal::passwords(text).into_iter();
    keys.chain(passwords.chain(key_blocks(text)).map(str::to_owned)).filter(|value| !value.is_empty())
}

/// The key blocks in `text`, each from the header right before its footer. gitleaks' rule reads on to the next
/// `KEY-----`: after a header that stands alone (a search for one) that is the header of the block to hide.
fn key_blocks(text: &str) -> impl Iterator<Item = &str> {
    static FOOTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("-----END [A-Z0-9 _-]{0,100}PRIVATE KEY(?: BLOCK)?-----").expect("the footer's pattern compiles")
    });
    let blocks = FOOTER.find_iter(text).filter_map(|footer| {
        let header = text[..footer.start()].rfind("-----BEGIN ")?;
        Some(&text[header..footer.end()])
    });
    blocks.filter(|block| gitleaks::find(block).is_some())
}

/// The `part` of `text` with each line that holds one of `secrets` replaced by [`MASKED`].
fn hide<'a>(text: &'a str, part: Range<usize>, secrets: &BTreeSet<String>) -> Cow<'a, str> {
    let mut hidden = lines_with(text, secrets);
    hidden.retain(|lines| lines.start < part.end && lines.end > part.start);
    if hidden.is_empty() {
        return Cow::Borrowed(&text[part]);
    }
    let mut masked = String::with_capacity(part.len());
    let mut shown = part.start;
    for lines in hidden {
        masked.push_str(&text[shown..lines.start.max(shown)]);
        masked.push_str(MASKED);
        shown = lines.end.min(part.end);
    }
    masked.push_str(&text[shown..part.end]);
    masked.into()
}

/// The lines of `text` that hold one of `secrets`, each stretch of them apart from the next.
fn lines_with(text: &str, secrets: &BTreeSet<String>) -> Vec<Range<usize>> {
    let line_start = |at: usize| text[..at].rfind('\n').map_or(0, |end| end + 1);
    let line_end = |at: usize| text[at..].find('\n').map_or(text.len(), |end| at + end);
    let lines: BTreeSet<(usize, usize)> = secrets
        .iter()
        .flat_map(|secret| text.match_indices(secret.as_str()))
        .map(|(at, secret)| (line_start(at), line_end(at + secret.len())))
        .collect();
    let mut stretches: Vec<Range<usize>> = Vec::new();
    for (start, end) in lines {
        match stretches.last_mut() {
            // Secrets that share a line (a password before a key block) are one stretch, up to where the last ends.
            Some(before) if start < before.end => before.end = before.end.max(end),
            _ => stretches.push(start..end),
        }
    }
    stretches
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real-looking secrets, put together at run time so the repository's own gitleaks hook doesn't flag this file.
    fn made_up(prefix: &str, body: &str) -> String {
        format!("{prefix}{body}")
    }

    #[test]
    fn plain_words_about_secrets_pass() {
        for text in [
            "API key renewal is due on 2027-01-15",
            "Password reset flow uses argon2id",
            "Never put passwords in the repo",
            "GitHub 帳號 leepokai，訂單 20261218",
            "Clerk secret key is set as a GitHub environment secret",
            "Rotate the token: the old one expires on Friday",
            "sk-learn-pipeline-helper is the package name",
            "The password field is required",
            "密碼要 12 碼以上",
            "Stripe test card 4242 4242 4242 4242",
            "Phone of the dentist: 02-2345-6789",
            "Order 123-45-6789 shipped",
            "token: 這個專案的權杖存放在鑰匙圈裡面不在程式碼",
            "DB password comes from $DB_PASSWORD",
            "Access token: rotates-every-90-days-via-ci",
            "Key file: codync-release-2026.keystore",
            "auth: handled by Clerk since v2.40",
        ] {
            assert_eq!(find(text), None, "{text}");
        }
    }

    #[test]
    fn real_secrets_are_named() {
        let aws = made_up("AKIA", "Z7QW3R5T2YXP4LMN");
        assert_eq!(find(&format!("AWS key {aws}")), Some("aws-access-token"));
        let github = made_up("ghp_", "R8xK2mP9qL4vN7wT3yH6jB1cF5dG0sA2eZ8u");
        assert_eq!(find(&format!("token {github}")), Some("github-pat"));
        let pem = format!(
            "-----BEGIN {} KEY-----\n{}\n-----END {} KEY-----",
            "RSA PRIVATE",
            "MIIEowIBAAKCAQEAu1SU1LfVLPHCozMxH2Mo4lgOEePzNm0tRgeLezV6ffAt0gun\nVTLw7onLRnrq0/IzW7yWR7QkrmBL7jTKEn5u+qKhbwKfBstIs+bMY2Zkp18gnTxK",
            "RSA PRIVATE"
        );
        assert_eq!(find(&pem), Some("private-key"));
        assert_eq!(find("Wi-Fi password is hunter22"), Some("password"));
        assert_eq!(find("我的密碼是 1234abcd"), Some("password"));
        assert_eq!(find("Card 4539 1488 0343 6467"), Some("card number"));
        assert_eq!(find("身分證 A123456789"), Some("national ID number"));
    }

    fn pem() -> [String; 3] {
        let kind = "RSA PRIVATE";
        [
            format!("-----BEGIN {kind} KEY-----"),
            "MIIEowIBAAKCAQEAu1SU1LfVLPHCozMxH2Mo4lgOEePzNm0tRgeLezV6ffAt0gun\nVTLw7onLRnrq0/IzW7yWR7QkrmBL7jTKEn5u+qKhbwKfBstIs+bMY2Zkp18gnTxK".into(),
            format!("-----END {kind} KEY-----"),
        ]
    }

    #[test]
    fn a_key_block_made_whole_over_two_changes_is_added() {
        let [header, body, footer] = pem();
        let first = format!("{header}\n");
        assert_eq!(added(None, &first), None);
        assert_eq!(added(Some(&first), &format!("{header}\n{body}\n{footer}\n")), Some("private-key"));
        let most = format!("{header}\n{body}\n");
        assert_eq!(added(None, &most), None);
        assert_eq!(added(Some(&most), &format!("{most}{footer}\n")), Some("private-key"));
    }

    #[test]
    fn a_secret_the_file_held_is_not_added_again() {
        let [header, body, footer] = pem();
        let held = format!("{header}\n{body}\n{footer}\n");
        assert_eq!(added(Some(&held), &format!("{held}- Likes tea\n")), None);
        assert_eq!(added(Some(&held), &format!("{held}{held}")), Some("private-key"));
    }

    #[test]
    fn a_key_block_whose_body_is_swapped_is_added() {
        let [header, body, footer] = pem();
        let held = format!("{header}\n{body}\n{footer}\n");
        let swapped = body.replace("MIIEow", "MIIEpA").replace("Zkp18g", "Zkq29h");
        let after = format!("{header}\n{swapped}\n{footer}\n");
        assert_eq!(added(Some(&held), &after), Some("private-key"));
    }

    #[test]
    fn a_log_loses_only_the_lines_that_hold_a_secret() {
        let github = made_up("ghp_", "R8xK2mP9qL4vN7wT3yH6jB1cF5dG0sA2eZ8u");
        let [header, body, footer] = pem();
        let log = format!(
            "building\ntoken {github}\n1767312000008 tests passed\n{header}\n{body}\n{footer}\nagain {github} \
             password is hunter22\ndone"
        );
        assert_eq!(mask(&log), "building\n[withheld]\n1767312000008 tests passed\n[withheld]\n[withheld]\ndone");
        assert!(matches!(mask("nothing to hide\n"), Cow::Borrowed(_)));
    }

    /// The stretch to hide is as long as the longest of the secrets that share a line.
    #[test]
    fn a_key_block_goes_whole_whatever_else_is_on_its_first_or_last_line() {
        let github = made_up("ghp_", "R8xK2mP9qL4vN7wT3yH6jB1cF5dG0sA2eZ8u");
        let [header, body, footer] = pem();
        for (before, after) in [
            ("password is hunter22 ".to_owned(), String::new()),
            (format!("{github} "), format!(" {github}")),
            (String::new(), format!("{header}\n{body}\n{footer}")),
        ] {
            let log = format!("building\n{before}{header}\n{body}\n{footer}{after}\ndone");
            assert_eq!(mask(&log), "building\n[withheld]\ndone", "{before}…{after}");
        }
    }

    /// gitleaks' rule ends a block at the next `KEY-----`: after a header that stands alone, the next block's own.
    #[test]
    fn a_key_block_goes_whole_after_a_header_that_stands_alone() {
        let [header, body, footer] = pem();
        let between = "src/keys.rs: 12 places read a key, none of them writes one\n".repeat(2);
        let log = format!("building\ngrep '{header}' src\n{between}{header}\n{body}\n{footer}\ndone");
        assert_eq!(mask(&log), "building\n[withheld]\ndone");
    }

    #[test]
    fn a_word_that_makes_a_rule_see_an_old_hash_adds_nothing() {
        let held = format!("- Release commit {}\n", made_up("dff2a2209e202c33e3d9", "f55bfcb3d7d41dbd4473"));
        let after = format!("{held}- Sourcegraph indexes the repo.\n");
        assert_eq!(find(&after), Some("sourcegraph-access-token"));
        assert_eq!(added(Some(&held), &after), None);
    }
}
