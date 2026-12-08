//! Approval options as a card serializes them: the agent crate's recognized scope attached, exact duplicates folded away.

use codync_agent::acp::PermissionOption;
use codync_agent::permission::PermissionScope;
use serde_json::{Value, json};

/// Options as the card sends them, with `scope` where it is certain and exact duplicates folded away.
pub(super) fn serialized(backend: &str, options: &[PermissionOption]) -> Vec<Value> {
    let scopes: Vec<Option<&'static str>> = codync_agent::permission::scopes(backend, options)
        .into_iter()
        .map(|scope| scope.map(PermissionScope::as_str))
        .collect();
    let mut seen = Vec::new();
    options
        .iter()
        .zip(scopes)
        .filter_map(|(o, scope)| {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn option(id: &str, name: &str, kind: &str) -> PermissionOption {
        let params = serde_json::json!({"toolCall": {}, "options": [{"optionId": id, "name": name, "kind": kind}]});
        codync_agent::acp::Permission::parse(&params).options.remove(0)
    }

    #[test]
    fn writes_the_agent_crates_recognized_scopes_into_card_options() {
        let options = vec![
            option("allow_once", "", "allow_once"),
            option("allow_session", "", "allow_always"),
            option("allow_always", "", "allow_always"),
            option("allow_always_global", "", "allow_always"),
            option("reject_once", "", "reject_once"),
        ];
        let serialized = serialized("devin", &options);
        assert_eq!(serialized.len(), 5);
        assert!(!serialized[0].as_object().unwrap().contains_key("scope"));
        assert_eq!(serialized[1]["scope"], "session");
        assert_eq!(serialized[2]["scope"], "project");
        assert_eq!(serialized[3]["scope"], "global");
        assert!(!serialized[4].as_object().unwrap().contains_key("scope"));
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
