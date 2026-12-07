//! The persistent scope an approval option declares, when a known agent declares one unambiguously.

use codync_agent::acp::PermissionOption;
use serde_json::{Value, json};

/// Options as the card sends them, with `scope` where it is certain and exact duplicates folded away.
pub(super) fn serialized(backend: &str, options: &[PermissionOption]) -> Vec<Value> {
    let scopes: Vec<Option<&'static str>> = options.iter().map(|o| direct_scope(backend, o)).collect();
    let has_global = scopes.contains(&Some("global"));
    let mut seen = Vec::new();
    options
        .iter()
        .zip(scopes)
        .filter_map(|(o, direct)| {
            let scope = direct.or_else(|| project_scope(backend, o, has_global));
            let id = o.id.as_deref().unwrap_or_default();
            let name = o.name.as_deref().unwrap_or_default();
            let kind = o.kind.as_deref().unwrap_or_default();
            // Only the same option id is certainly the same choice: two rows that merely look alike may still mean
            // different reaches to their agent, however well their scope was recognized.
            let key = (id.to_owned(), kind.to_owned(), name.trim().to_owned(), scope.unwrap_or_default());
            if seen.contains(&key) {
                return None;
            }
            seen.push(key);
            let mut value = json!({"optionId": id, "name": name, "kind": kind});
            if let Some(scope) = scope {
                value["scope"] = scope.into();
            }
            Some(value)
        })
        .collect()
}

/// A scope the option's own id or words state, without looking at its siblings. Names count only for the agent
/// whose permission vocabulary they are: another agent's identical sentence need not mean the same reach.
fn direct_scope(backend: &str, o: &PermissionOption) -> Option<&'static str> {
    if o.kind.as_deref() != Some("allow_always") {
        return None;
    }
    let id = o.id.as_deref().unwrap_or_default();
    let name = o.name.as_deref().unwrap_or_default().trim().to_lowercase();
    match backend {
        "devin" => {
            if id == "allow_session" {
                return Some("session");
            }
            if id == "allow_always_global" {
                return Some("global");
            }
            if project_named(&name) {
                return Some("project");
            }
        }
        "codex" if id == "allow-always" => {
            return Some("session");
        }
        _ => {}
    }
    None
}

/// Devin's project-scoped shell wording names the project id in backticks; a loose substring is not evidence:
/// another permission's words may mention a project or a session while meaning a tool or server reach instead.
fn project_named(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("yes, always allow `") else {
        return false;
    };
    let Some((command, target)) = rest.strip_suffix('`').and_then(|n| n.rsplit_once("` commands in `")) else {
        return false;
    };
    !command.trim().is_empty() && !target.trim().is_empty()
}

/// Devin's `allow_always` is the project scope only beside the explicitly global choice; alone it could mean anything.
fn project_scope(backend: &str, o: &PermissionOption, has_global: bool) -> Option<&'static str> {
    (backend == "devin"
        && has_global
        && o.kind.as_deref() == Some("allow_always")
        && o.id.as_deref() == Some("allow_always"))
    .then_some("project")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(id: &str, name: &str, kind: &str) -> PermissionOption {
        let params = serde_json::json!({"toolCall": {}, "options": [{"optionId": id, "name": name, "kind": kind}]});
        codync_agent::acp::Permission::parse(&params).options.remove(0)
    }

    fn scopes(backend: &str, options: &[PermissionOption]) -> Vec<Option<String>> {
        serialized(backend, options).iter().map(|o| o["scope"].as_str().map(str::to_owned)).collect()
    }

    #[test]
    fn infers_the_devin_scopes_even_when_their_names_are_blank() {
        let options = vec![
            option("allow_once", "", "allow_once"),
            option("allow_session", "", "allow_always"),
            option("allow_always", "", "allow_always"),
            option("allow_always_global", "", "allow_always"),
            option("reject_once", "", "reject_once"),
        ];
        assert_eq!(
            scopes("devin", &options),
            [None, Some("session".into()), Some("project".into()), Some("global".into()), None]
        );
    }

    #[test]
    fn infers_the_devin_scopes_from_its_wordings() {
        let options = vec![
            option("allow_once", "Allow", "allow_once"),
            option("allow_session", "Yes, allow `git` commands (this session)", "allow_always"),
            option("allow_always", "Yes, always allow `git` commands in `project-1`", "allow_always"),
            option("allow_always_global", "Yes, always allow `git` commands in all projects", "allow_always"),
            option("reject_once", "Reject", "reject_once"),
        ];
        assert_eq!(
            scopes("devin", &options),
            [None, Some("session".into()), Some("project".into()), Some("global".into()), None]
        );
    }

    #[test]
    fn infers_the_codex_session_scope() {
        let options = vec![option("allow-always", "", "allow_always")];
        assert_eq!(scopes("codex", &options), [Some("session".into())]);
    }

    #[test]
    fn another_agents_identical_words_do_not_verify_a_scope() {
        let options = vec![
            option("allow_session", "Yes, for this session", "allow_always"),
            option("allow_always", "Yes, always allow `git` commands in `project-1`", "allow_always"),
            option("allow_always_global", "Yes, always allow `git` commands in all projects", "allow_always"),
        ];
        assert_eq!(scopes("other", &options), [None, None, None]);
    }

    #[test]
    fn leaves_unknown_or_ambiguous_scopes_absent() {
        let options = vec![
            option("allow_always", "Always allow", "allow_always"),
            option("allow-with-updates", "Yes, and don't ask again", "allow_always"),
            option("allow_session", "Yes, for this session", "allow_once"),
        ];
        assert_eq!(scopes("devin", &options), [None, None, None]);
    }

    #[test]
    fn leaves_a_loose_scope_mention_and_an_empty_project_unscoped() {
        let options = vec![
            option("tool-session", "Allow this tool (this session)", "allow_always"),
            option("server-session", "Allow server (this session)", "allow_always"),
            option("empty-project", "Yes, always allow `git` commands in ` `", "allow_always"),
        ];
        assert_eq!(scopes("devin", &options), [None, None, None]);
    }

    #[test]
    fn deduplicates_only_a_choice_known_to_be_the_same() {
        let options = vec![
            option("one", "Always allow", "allow_always"),
            option("one", "Always allow", "allow_always"),
            option("two", "Always allow", "allow_always"),
            option("allow_session", "Yes, for this session", "allow_always"),
            option("session-too", "Yes, for this session", "allow_always"),
            option("other", "Always allow this tool", "allow_always"),
        ];
        let serialized = serialized("devin", &options);
        assert_eq!(serialized.len(), 5);
        assert_eq!(serialized[0]["optionId"], "one");
        assert_eq!(serialized[1]["optionId"], "two");
        assert_eq!(serialized[2]["optionId"], "allow_session");
        assert_eq!(serialized[2]["scope"], "session");
        assert_eq!(serialized[3]["optionId"], "session-too");
        assert!(!serialized[3].as_object().unwrap().contains_key("scope"));
        assert_eq!(serialized[4]["optionId"], "other");
    }
}
