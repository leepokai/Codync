//! gitleaks' default rules (`gitleaks.toml`, v8.30.1, MIT: `GITLEAKS-LICENSE`), run the way gitleaks runs them on
//! text with no file path: a rule is tried only when one of its keywords is in the text, its secret is its capture
//! group (or the whole match), a rule with an entropy floor needs a secret above it, and the global and the rule's
//! allowlists let a finding go. Rules scoped to a file path don't apply. As in Go, `\w`, `\d`, `\s` and `\b` are
//! ASCII, so a run of Chinese prose is never a high-entropy value.
//!
//! To update: replace `gitleaks.toml` with the release's `config/gitleaks.toml` (the version the repository's
//! pre-commit hook runs), unedited; `every_rule_compiles` says when a rule needs the loader to change.

use regex::bytes::{Regex, RegexBuilder};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

const CONFIG: &str = include_str!("gitleaks.toml");

#[derive(Deserialize)]
struct Config {
    allowlist: AllowlistConfig,
    rules: Vec<RuleConfig>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleConfig {
    id: String,
    regex: Option<String>,
    path: Option<String>,
    #[serde(default)]
    secret_group: usize,
    entropy: Option<f64>,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    allowlists: Vec<AllowlistConfig>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AllowlistConfig {
    #[serde(default)]
    regexes: Vec<String>,
    regex_target: Option<String>,
    #[serde(default)]
    stopwords: Vec<String>,
    #[serde(default)]
    paths: Vec<String>,
    condition: Option<String>,
}

/// One rule, its regex compiled the first time a text holds one of its keywords.
struct Rule {
    id: String,
    pattern: String,
    regex: OnceLock<Option<Regex>>,
    secret_group: usize,
    entropy: Option<f64>,
    keywords: Vec<String>,
    allowlists: Vec<Allowlist>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Secret,
    Match,
    Line,
}

struct Allowlist {
    regexes: Vec<Regex>,
    target: Target,
    stopwords: Vec<String>,
    /// `condition = "AND"` over a path: no path here, so it never lets a finding go.
    needs_path: bool,
}

struct Rules {
    global: Allowlist,
    rules: Vec<Rule>,
}

static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let config: Config = toml::from_str(CONFIG).expect("the vendored gitleaks.toml parses");
    Rules {
        global: allowlist(&config.allowlist),
        rules: config
            .rules
            .into_iter()
            // A rule scoped to a file path (`.php`, `.tf`) has no file here, as has a rule with no content pattern.
            .filter(|rule| rule.path.is_none())
            .filter_map(|rule| {
                Some(Rule {
                    id: rule.id,
                    pattern: rule.regex?,
                    regex: OnceLock::new(),
                    secret_group: rule.secret_group,
                    entropy: rule.entropy,
                    keywords: rule.keywords.iter().map(|k| k.to_lowercase()).collect(),
                    allowlists: rule.allowlists.iter().map(allowlist).collect(),
                })
            })
            .collect(),
    }
});

/// A Go pattern in Rust's syntax: Go reads a `{` that starts no repetition (`{{`, `${VAR}`) as itself, Rust needs it
/// escaped.
fn rust_syntax(pattern: &str) -> String {
    let bytes = pattern.as_bytes();
    let mut out = String::with_capacity(pattern.len());
    let mut escaped = false;
    let mut in_class = false;
    for (i, ch) in pattern.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '[' {
            in_class = true;
        } else if ch == ']' {
            in_class = false;
        } else if ch == '{' && !in_class && !repetition(&bytes[i + 1..]) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Whether what follows a `{` is a repetition's `n}`, `n,}` or `n,m}`.
fn repetition(rest: &[u8]) -> bool {
    let Some(end) = rest.iter().position(|&b| b == b'}') else { return false };
    let inside = &rest[..end];
    let mut parts = inside.splitn(2, |&b| b == b',');
    let first = parts.next().unwrap_or_default();
    !first.is_empty()
        && first.iter().all(u8::is_ascii_digit)
        && parts.next().is_none_or(|second| second.iter().all(u8::is_ascii_digit))
}

/// A rule Rust's regex can't take is left out (`None`), never a reason to refuse every write; the test names it.
fn compile(pattern: &str) -> Option<Regex> {
    RegexBuilder::new(&rust_syntax(pattern)).unicode(false).size_limit(64 << 20).build().ok()
}

fn allowlist(config: &AllowlistConfig) -> Allowlist {
    let and = config.condition.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("and"));
    Allowlist {
        regexes: config.regexes.iter().filter_map(|r| compile(r)).collect(),
        target: match config.regex_target.as_deref() {
            Some("match") => Target::Match,
            Some("line") => Target::Line,
            _ => Target::Secret,
        },
        stopwords: config.stopwords.iter().map(|w| w.to_lowercase()).collect(),
        needs_path: and && !config.paths.is_empty(),
    }
}

impl Allowlist {
    fn allows(&self, secret: &[u8], found: &[u8], line: &[u8]) -> bool {
        if self.needs_path {
            return false;
        }
        let target = match self.target {
            Target::Secret => secret,
            Target::Match => found,
            Target::Line => line,
        };
        if !target.is_empty() && self.regexes.iter().any(|r| r.is_match(target)) {
            return true;
        }
        // Lowercased only when a stopword could let it go: most allowlists have none.
        if self.stopwords.is_empty() || secret.is_empty() {
            return false;
        }
        let lower = String::from_utf8_lossy(secret).to_lowercase();
        self.stopwords.iter().any(|w| lower.contains(w.as_str()))
    }
}

/// The id of the first gitleaks rule that finds a secret in `text` (`github-pat`, `private-key`), or `None`.
pub fn find(text: &str) -> Option<&'static str> {
    let rules = &*RULES;
    let lower = text.to_lowercase();
    let bytes = text.as_bytes();
    rules.rules.iter().find(|rule| !rule.secrets(bytes, &lower, &rules.global).is_empty()).map(|rule| rule.id.as_str())
}

/// Each secret gitleaks' rules find in `text`: its rule's id and its value.
pub fn findings(text: &str) -> Vec<(&'static str, String)> {
    let rules = &*RULES;
    let lower = text.to_lowercase();
    let bytes = text.as_bytes();
    rules
        .rules
        .iter()
        .flat_map(|rule| {
            rule.secrets(bytes, &lower, &rules.global)
                .into_iter()
                .map(|secret| (rule.id.as_str(), String::from_utf8_lossy(secret).into_owned()))
        })
        .collect()
}

impl Rule {
    /// The secrets the rule finds in `text`.
    fn secrets<'t>(&self, text: &'t [u8], lower: &str, global: &Allowlist) -> Vec<&'t [u8]> {
        if !self.keywords.is_empty() && !self.keywords.iter().any(|k| lower.contains(k.as_str())) {
            return Vec::new();
        }
        let Some(regex) = self.regex.get_or_init(|| compile(&self.pattern)) else { return Vec::new() };
        regex
            .find_iter(text)
            .filter_map(|found| {
                let found_bytes = trim_newlines(found.as_bytes());
                let secret = self.secret(regex, found_bytes);
                if self.entropy.is_some_and(|floor| entropy(secret) <= floor) {
                    return None;
                }
                let line = line_of(text, found.start(), found.start() + found_bytes.len());
                let allowed = global.allows(secret, found_bytes, line)
                    || self.allowlists.iter().any(|a| a.allows(secret, found_bytes, line));
                (!allowed).then_some(secret)
            })
            .collect()
    }

    /// The secret of a match: the rule's capture group, or the first one that took part, or the whole match.
    fn secret<'a>(&self, regex: &Regex, found: &'a [u8]) -> &'a [u8] {
        let Some(groups) = regex.captures(found) else { return found };
        if groups.len() < 2 {
            return found;
        }
        if self.secret_group > 0 {
            return groups.get(self.secret_group).map_or(found, |g| &found[g.range()]);
        }
        (1..groups.len()).find_map(|i| groups.get(i).filter(|g| !g.is_empty())).map_or(found, |g| &found[g.range()])
    }
}

fn trim_newlines(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| b != b'\n').unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|&b| b != b'\n').map_or(start, |i| i + 1);
    &bytes[start..end]
}

/// The lines a match spans, whole.
fn line_of(text: &[u8], start: usize, end: usize) -> &[u8] {
    let from = text[..start].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let to = text[end..].iter().position(|&b| b == b'\n').map_or(text.len(), |i| end + i);
    &text[from..to.max(from)]
}

/// Shannon entropy as gitleaks counts it: per character, over the length in bytes.
fn entropy(secret: &[u8]) -> f64 {
    let text = String::from_utf8_lossy(secret);
    if text.is_empty() {
        return 0.0;
    }
    let mut counts: HashMap<char, usize> = HashMap::new();
    for ch in text.chars() {
        *counts.entry(ch).or_default() += 1;
    }
    let length = text.len() as f64;
    counts
        .values()
        .map(|&n| {
            let p = n as f64 / length;
            -p * p.log2()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_compiles() {
        let config: Config = toml::from_str(CONFIG).unwrap();
        let mut broken: Vec<String> = Vec::new();
        for rule in config.rules.iter().filter(|r| r.path.is_none()) {
            if let Some(regex) = &rule.regex
                && compile(regex).is_none()
            {
                broken.push(rule.id.clone());
            }
            for list in &rule.allowlists {
                broken
                    .extend(list.regexes.iter().filter(|r| compile(r).is_none()).map(|r| format!("{}: {r}", rule.id)));
            }
        }
        broken.extend(config.allowlist.regexes.iter().filter(|r| compile(r).is_none()).cloned());
        assert!(broken.is_empty(), "rules Rust's regex can't take: {broken:?}");
        assert!(RULES.rules.len() > 200, "{}", RULES.rules.len());
    }

    #[test]
    fn entropy_matches_gitleaks() {
        assert!(entropy(b"aaaa").abs() < f64::EPSILON);
        assert!((entropy(b"ab") - 1.0).abs() < 1e-9);
    }
}
