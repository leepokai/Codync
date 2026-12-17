//! Commands the user allowed with "always allow" on an approval card, kept by the host on the bot
//! (`BotConfig::always_allowed_commands`): an agent's own always-allow lasts only for its session, and each
//! thread is a new session, so without this the same command asks again in every thread. A later request for
//! an allowed command is answered without a card (`Actor::on_permission`, `Actor::answer_background`), never
//! under a ceiling and never in a plan thread: those checks stay with the caller. Only shell commands are
//! remembered: a file edit's grant has no command line to match on, and remembering it by title would let a
//! different edit through under the same words.

use crate::store::AlwaysAllowedCommand;
use codync_agent::acp::Permission;

/// The command line as a match key: whitespace runs collapse to one space and the ends trim. Applied to the
/// grant and to every later request alike, so a quoted run of spaces still matches itself; it is never what
/// runs, only how two requests are told apart.
pub(super) fn normalize(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The grant to remember when the user answered `permission` with `option_id`: only an `allow_always` answer
/// to a command, on `backend` from `cwd`. Anything else asks again next time, as before.
pub(super) fn rule_for(
    backend: &str,
    cwd: &str,
    permission: &Permission,
    option_id: &str,
) -> Option<AlwaysAllowedCommand> {
    let always = permission
        .options
        .iter()
        .any(|o| o.id.as_deref() == Some(option_id) && o.kind.as_deref() == Some("allow_always"));
    if !always {
        return None;
    }
    let command = normalize(permission.command.as_deref()?);
    (!command.is_empty()).then(|| AlwaysAllowedCommand { backend: backend.to_owned(), command, cwd: cwd.to_owned() })
}

/// Whether `rules` already let `backend` run `command` (none: the request runs no command) without asking.
pub(super) fn matches(rules: &[AlwaysAllowedCommand], backend: &str, command: Option<&str>) -> bool {
    let Some(command) = command.map(normalize) else { return false };
    !command.is_empty() && rules.iter().any(|rule| rule.backend == backend && rule.command == command)
}

/// Adds `rule` unless the bot already has it; whether it was new.
pub(crate) fn remember(rules: &mut Vec<AlwaysAllowedCommand>, rule: AlwaysAllowedCommand) -> bool {
    if rules.contains(&rule) {
        return false;
    }
    rules.push(rule);
    true
}

/// Drops `backend`'s grant for `command` (normalized as [`normalize`]); whether anything was dropped.
pub(crate) fn revoke(rules: &mut Vec<AlwaysAllowedCommand>, backend: &str, command: &str) -> bool {
    let command = normalize(command);
    let before = rules.len();
    rules.retain(|rule| !(rule.backend == backend && rule.command == command));
    rules.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn permission(command: Option<&str>) -> Permission {
        let input = command.map_or_else(|| json!({}), |c| json!({"command": c}));
        Permission::parse(&json!({
            "sessionId": "s1",
            "toolCall": {"toolCallId": "t1", "title": "Run", "kind": "execute", "rawInput": input},
            "options": [
                {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
                {"optionId": "never", "name": "Never", "kind": "reject_always"},
            ],
        }))
    }

    #[test]
    fn only_an_always_allow_answer_to_a_command_is_remembered() {
        let ask = permission(Some("git status"));
        assert_eq!(rule_for("cursor", "/work", &ask, "once"), None, "allow once is not a grant");
        assert_eq!(rule_for("cursor", "/work", &ask, "never"), None, "nor is never");
        assert_eq!(
            rule_for("cursor", "/work", &ask, "always"),
            Some(AlwaysAllowedCommand { backend: "cursor".into(), command: "git status".into(), cwd: "/work".into() })
        );
        assert_eq!(rule_for("cursor", "/work", &permission(None), "always"), None, "no command, nothing to match");
        assert_eq!(rule_for("cursor", "/work", &permission(Some("  ")), "always"), None, "an empty command either");
    }

    #[test]
    fn a_grant_matches_only_the_same_backend_and_command() {
        let mut rules = Vec::new();
        let rule = rule_for("cursor", "/work", &permission(Some("git   status ")), "always").expect("a grant");
        assert!(remember(&mut rules, rule.clone()), "the first grant is new");
        assert!(!remember(&mut rules, rule), "the same grant again is not");
        assert!(matches(&rules, "cursor", Some("git status")), "whitespace runs collapse");
        assert!(!matches(&rules, "claude", Some("git status")), "another agent's grant");
        assert!(!matches(&rules, "cursor", Some("git push")), "another command");
        assert!(!matches(&rules, "cursor", None), "a request with no command");
        assert!(!matches(&rules, "cursor", Some(" ")), "an empty command");
        assert!(!revoke(&mut rules, "claude", "git status"), "another agent's grant stays");
        assert!(revoke(&mut rules, "cursor", " git  status "), "revoking drops it, whitespace included");
        assert!(rules.is_empty(), "nothing left to allow");
        assert!(!revoke(&mut rules, "cursor", "git status"), "revoking again drops nothing");
    }
}
