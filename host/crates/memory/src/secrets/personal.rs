//! The secrets of a person rather than of code, which gitleaks doesn't look for: each found only as a value that
//! validates, never by a word alone.

use regex::Regex;
use std::sync::LazyLock;

/// Each personal secret in `text`: its kind and its value.
pub(super) fn findings(text: &str) -> Vec<(&'static str, String)> {
    let passwords = passwords(text).into_iter().map(|value| ("password", value.to_owned()));
    let cards = digit_runs(text).into_iter().filter(|run| card(run)).map(|run| ("card number", run));
    let ids = national_ids(text).into_iter().map(|id| ("national ID number", id));
    passwords.chain(cards).chain(ids).collect()
}

/// The passwords `text` gives, each a label right before its value: "password is hunter22", "密碼是 1234". A value
/// of letters alone ("password is required.") or a reference to where it lives (`$DB_PASSWORD`) is no password.
pub(super) fn passwords(text: &str) -> Vec<&str> {
    static LABELED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)(?:password|passwd|passcode|passphrase|密碼|密码)\s*(?:is|was|=|:|：|是|為|为)\s*(["'`「]?)([^\s"'`」，。、,;]{4,})"#,
        )
        .expect("the password pattern compiles")
    });
    LABELED
        .captures_iter(text)
        .filter_map(|c| {
            let value = c.get(2)?.as_str();
            // A sentence's own punctuation isn't part of an unquoted value: "Password is required." holds none. A
            // quoted value is taken whole: `password: "sunshine!"` keeps its `!`.
            let quoted = c.get(1).is_some_and(|q| !q.is_empty());
            let value = if quoted { value } else { value.trim_end_matches(['.', '!', '?', ':', ')']) };
            let reference = value.starts_with(['$', '%', '<', '{']);
            let masked = value.chars().all(|c| matches!(c, '*' | '•' | '.' | 'x' | 'X'));
            (!reference && !masked && value.chars().any(|c| !c.is_alphabetic())).then_some(value)
        })
        .collect()
}

/// Card numbers anyone may publish: the payment processors' test cards.
const TEST_CARDS: &[&str] = &[
    "4242424242424242",
    "4000056655665556",
    "4111111111111111",
    "4012888888881881",
    "5555555555554444",
    "5200828282828210",
    "5105105105105100",
    "2223003122003222",
    "378282246310005",
    "371449635398431",
    "6011111111111117",
    "6011000990139424",
    "3056930009020004",
    "36227206271667",
    "3566002020360505",
    "6200000000000005",
];

/// A run of 13–19 digits that passes Luhn and isn't a published test card.
fn card(digits: &str) -> bool {
    (13..=19).contains(&digits.len()) && luhn(digits) && !TEST_CARDS.contains(&digits)
}

/// A Taiwan national ID that passes its checksum (`A123456789`). A number with no checksum (a US SSN, an account
/// number) can't be told from any other, so it isn't looked for.
fn national_ids(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let alone = |start: usize, len: usize| {
        let before = start > 0 && chars[start - 1].is_ascii_alphanumeric();
        let after = chars.get(start + len).is_some_and(char::is_ascii_alphanumeric);
        !before && !after
    };
    chars
        .windows(10)
        .enumerate()
        .filter(|(start, w)| alone(*start, 10) && taiwan_id(w))
        .map(|(_, w)| w.iter().collect())
        .collect()
}

fn taiwan_id(w: &[char]) -> bool {
    // The letter's two-digit code, in the order the Ministry of the Interior assigns them.
    const LETTERS: &str = "ABCDEFGHJKLMNPQRSTUVXYWZIO";
    let Some(code) = LETTERS.find(w[0]).map(|i| i + 10) else { return false };
    if !matches!(w[1], '1' | '2' | '8' | '9') || !w[1..].iter().all(char::is_ascii_digit) {
        return false;
    }
    let digits: Vec<usize> = w[1..].iter().filter_map(|c| c.to_digit(10)).map(|d| d as usize).collect();
    let weighted: usize = digits[..8].iter().zip((1..=8).rev()).map(|(d, weight)| d * weight).sum();
    (code / 10 + code % 10 * 9 + weighted + digits[8]).is_multiple_of(10)
}

/// Runs of digits, allowing single spaces or dashes between groups (`4111 1111 1111 1111`).
fn digit_runs(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut runs = vec![String::new()];
    for (i, &ch) in chars.iter().enumerate() {
        let joins = (ch == ' ' || ch == '-')
            && i > 0
            && chars[i - 1].is_ascii_digit()
            && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if ch.is_ascii_digit() {
            runs.last_mut().expect("starts with one run").push(ch);
        } else if !joins && runs.last().is_some_and(|run| !run.is_empty()) {
            runs.push(String::new());
        }
    }
    runs.retain(|run| !run.is_empty());
    runs
}

fn luhn(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i % 2 == 1 { if d * 2 > 9 { d * 2 - 9 } else { d * 2 } } else { d }
        })
        .sum();
    sum.is_multiple_of(10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taiwan_id_counts_only_with_its_checksum() {
        assert_eq!(national_ids("A123456789"), ["A123456789"]);
        assert_eq!(national_ids("A123456788"), [] as [&str; 0]);
        assert_eq!(national_ids("XA123456789"), [] as [&str; 0]);
    }

    #[test]
    fn a_sentence_about_a_password_holds_none() {
        assert_eq!(passwords("Password is required."), [] as [&str; 0]);
        assert_eq!(passwords("The password is optional!"), [] as [&str; 0]);
        assert_eq!(passwords("Password is hunter22."), ["hunter22"]);
    }

    #[test]
    fn a_quoted_password_keeps_its_punctuation() {
        assert_eq!(passwords(r#"password: "sunshine!""#), ["sunshine!"]);
        assert_eq!(passwords("password is 'hello?'"), ["hello?"]);
    }
}
