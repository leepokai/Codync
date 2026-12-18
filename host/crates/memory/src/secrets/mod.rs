//! Secret detection on what memory would keep: values, never words. gitleaks' rules ([`gitleaks`]) find keys and
//! tokens; [`personal`] adds what gitleaks, built for code, doesn't look for: a password given in prose, a card
//! number that passes Luhn, a Taiwan national ID that passes its checksum. "Password reset flow uses argon2id" or "API key
//! renewal is due" mention a secret and hold none, so they pass.

mod gitleaks;
mod personal;

/// What `text` holds that looks like a secret, named for the one who wrote it (`github-pat`, `password`), never the
/// value; `None` when nothing does.
pub fn find(text: &str) -> Option<&'static str> {
    gitleaks::find(text).or_else(|| personal::findings(text).first().copied())
}

/// A secret `after` holds more often than `before` did, so a change made it whole, even one whose new lines hold none
/// alone (a key block written header first, then body and footer); secrets the file already held don't count again.
pub fn added(before: Option<&str>, after: &str) -> Option<&'static str> {
    let all = |text: &str| {
        let mut kinds = gitleaks::findings(text);
        kinds.extend(personal::findings(text));
        kinds
    };
    let mut held = before.map(all).unwrap_or_default();
    all(after).into_iter().find(|kind| match held.iter().position(|k| k == kind) {
        Some(at) => {
            held.swap_remove(at);
            false
        }
        None => true,
    })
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
}
