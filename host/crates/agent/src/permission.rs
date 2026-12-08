//! The persistent reach an approval option declares, when a known agent declares one unambiguously.
//!
//! ACP has no scope field on a permission option. These are the agents' own vocabularies, read conservatively:
//! an unknown agent, an unknown id or wording that only mentions a scope loosely means no scope at all.

use crate::acp::PermissionOption;
use crate::backends::agent_id;

/// How far a persistent approval reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionScope {
    /// The session it was picked in.
    Session,
    /// The project it was picked in.
    Project,
    /// Every project.
    Global,
}

impl PermissionScope {
    /// The wire name clients already read.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Project => "project",
            Self::Global => "global",
        }
    }
}

/// The persistent scope of each of a permission request's options, in their order. `backend` may name the harness
/// or its registry entry; only exact known facts count, so an option whose reach is uncertain gets `None`.
pub fn scopes(backend: &str, options: &[PermissionOption]) -> Vec<Option<PermissionScope>> {
    let agent = agent_id(backend);
    let direct: Vec<Option<PermissionScope>> = options.iter().map(|o| direct_scope(agent, o)).collect();
    let has_global = direct.contains(&Some(PermissionScope::Global));
    options.iter().zip(direct).map(|(o, direct)| direct.or_else(|| project_scope(agent, o, has_global))).collect()
}

/// A scope the option's own id or words state, without looking at its siblings. Names count only for the agent
/// whose permission vocabulary they are: another agent's identical sentence need not mean the same reach.
fn direct_scope(agent: &str, o: &PermissionOption) -> Option<PermissionScope> {
    if o.kind.as_deref() != Some("allow_always") {
        return None;
    }
    let id = o.id.as_deref().unwrap_or_default();
    let name = o.name.as_deref().unwrap_or_default().trim().to_lowercase();
    match agent {
        "devin" => {
            if id == "allow_session" {
                return Some(PermissionScope::Session);
            }
            if id == "allow_always_global" {
                return Some(PermissionScope::Global);
            }
            if project_named(&name) {
                return Some(PermissionScope::Project);
            }
        }
        "codex" if id == "allow-always" => {
            return Some(PermissionScope::Session);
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
fn project_scope(agent: &str, o: &PermissionOption, has_global: bool) -> Option<PermissionScope> {
    (agent == "devin"
        && has_global
        && o.kind.as_deref() == Some("allow_always")
        && o.id.as_deref() == Some("allow_always"))
    .then_some(PermissionScope::Project)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(id: &str, name: &str, kind: &str) -> PermissionOption {
        PermissionOption { id: Some(id.into()), name: Some(name.into()), kind: Some(kind.into()) }
    }

    fn names(backend: &str, options: &[PermissionOption]) -> Vec<Option<&'static str>> {
        scopes(backend, options).into_iter().map(|scope| scope.map(PermissionScope::as_str)).collect()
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
        assert_eq!(names("devin", &options), [None, Some("session"), Some("project"), Some("global"), None]);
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
        assert_eq!(names("devin", &options), [None, Some("session"), Some("project"), Some("global"), None]);
    }

    #[test]
    fn infers_the_codex_session_scope_from_the_harness_or_registry_id() {
        let options = vec![option("allow-always", "", "allow_always")];
        assert_eq!(names("codex", &options), [Some("session")]);
        assert_eq!(names("codex-acp", &options), [Some("session")]);
    }

    #[test]
    fn another_agents_identical_words_do_not_verify_a_scope() {
        let options = vec![
            option("allow_session", "Yes, for this session", "allow_always"),
            option("allow_always", "Yes, always allow `git` commands in `project-1`", "allow_always"),
            option("allow_always_global", "Yes, always allow `git` commands in all projects", "allow_always"),
        ];
        assert_eq!(names("other", &options), [None, None, None]);
    }

    #[test]
    fn leaves_unknown_or_ambiguous_scopes_absent() {
        let options = vec![
            option("allow_always", "Always allow", "allow_always"),
            option("allow-with-updates", "Yes, and don't ask again", "allow_always"),
            option("allow_session", "Yes, for this session", "allow_once"),
        ];
        assert_eq!(names("devin", &options), [None, None, None]);
    }

    #[test]
    fn leaves_a_loose_scope_mention_and_an_empty_project_unscoped() {
        let options = vec![
            option("tool-session", "Allow this tool (this session)", "allow_always"),
            option("server-session", "Allow server (this session)", "allow_always"),
            option("empty-project", "Yes, always allow `git` commands in ` `", "allow_always"),
        ];
        assert_eq!(names("devin", &options), [None, None, None]);
    }

    #[test]
    fn scope_names_are_the_wire_names() {
        assert_eq!(PermissionScope::Session.as_str(), "session");
        assert_eq!(PermissionScope::Project.as_str(), "project");
        assert_eq!(PermissionScope::Global.as_str(), "global");
    }
}
