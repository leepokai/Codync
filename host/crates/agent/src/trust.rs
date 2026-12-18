//! Workspace trust: an agent that refuses to work in a folder its user never trusted until it is started with its
//! official flag for that ("Workspace Trust Required"). Cursor's `cursor-agent acp` does since 2026.12
//! (docs/upstream-agents/cursor.md): the guard keeps a strange folder's own `.cursor` config (its MCP servers, rules)
//! from loading unasked. The crate only knows the agent's facts: which flag trusts the folder and how a refusal reads;
//! whether the user agreed is the host's to ask.

use crate::acp::{Failure, FailureKind, RpcError};
use crate::registry::Cmd;

/// Each agent's official launch flag that trusts the folder it starts in, by harness id.
const FLAGS: &[(&str, &str)] = &[("cursor", "--trust")];

/// How Cursor words its refusal (in `session/new`'s error answer: "Invalid request: Workspace Trust Required: <folder>
/// is not trusted…").
const REFUSAL: &str = "Workspace Trust Required";

/// Agent `backend`'s official flag that trusts the folder it starts in, when it has one.
pub fn flag(backend: &str) -> Option<&'static str> {
    FLAGS.iter().find(|(id, _)| *id == backend).map(|(_, flag)| *flag)
}

/// Adds `backend`'s trust flag to `cmd`, the agent's own CLI or its registry build (both `cursor-agent acp`); a
/// command the user set is theirs and never gets it. Whether it did.
pub fn add_flag(backend: &str, cmd: &mut Cmd) -> bool {
    let Some(flag) = flag(backend) else { return false };
    if cmd.args.split_whitespace().any(|arg| arg == flag) {
        return true;
    }
    if !cmd.args.is_empty() {
        cmd.args.push(' ');
    }
    cmd.args.push_str(flag);
    true
}

/// Whether an agent's launch `command` carries a trust flag.
pub fn in_command(command: &str) -> bool {
    command.split_whitespace().any(|part| FLAGS.iter().any(|(_, flag)| part == *flag))
}

/// `error` as the agent's refusal of an untrusted folder ([`FailureKind::FolderUntrusted`]) when it is one, else as it
/// was.
pub fn typed(error: anyhow::Error) -> anyhow::Error {
    if refused(&error) || !says_untrusted(&error) {
        return error;
    }
    let message = format!("{error:#}");
    error.context(Failure::new(FailureKind::FolderUntrusted, message))
}

/// Whether `error` is an agent's refusal of an untrusted folder, typed by [`typed`].
pub fn refused(error: &anyhow::Error) -> bool {
    // `downcast_ref` finds the `Failure` [`typed`] adds as context, under any context added since; `chain` doesn't.
    error.downcast_ref::<Failure>().is_some_and(|f| f.kind == FailureKind::FolderUntrusted)
}

/// Whether the agent's answer in `error` is its workspace-trust refusal.
fn says_untrusted(error: &anyhow::Error) -> bool {
    match error.chain().find_map(|c| c.downcast_ref::<RpcError>()) {
        Some(r) => r.message.contains(REFUSAL),
        None => format!("{error:#}").contains(REFUSAL),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error answer the first CI run of the upstream check got from cursor-agent 2026.12.15 (run 50223469931).
    fn cursor_refusal() -> anyhow::Error {
        RpcError {
            code: -32600,
            message: "Invalid request: Workspace Trust Required: /tmp/d/probe is not trusted. Run 'agent' in this \
                      folder interactively to decide, or start the ACP server with --trust, --yolo, or -f if you trust \
                      it."
            .into(),
            kind: None,
        }
        .into()
    }

    #[test]
    fn cursors_refusal_of_an_untrusted_folder_is_typed() {
        let error = typed(cursor_refusal());
        assert!(refused(&error));
        assert!(!refused(&typed(anyhow::anyhow!("agent process exited"))));
        assert!(!refused(&cursor_refusal()), "untyped until typed() reads it");
    }

    #[test]
    fn typing_twice_adds_one_failure() {
        let twice = typed(typed(cursor_refusal()));
        assert_eq!(format!("{twice:#}").matches(REFUSAL).count(), 2, "one context over the agent's answer: {twice:#}");
        assert!(refused(&twice.context("starting the agent")), "found under later context");
    }

    #[test]
    fn only_cursor_gets_its_trust_flag_once() {
        let mut cmd = Cmd { program: "cursor-agent".into(), args: "acp".into() };
        assert!(add_flag("cursor", &mut cmd));
        assert!(add_flag("cursor", &mut cmd));
        assert_eq!(cmd.args, "acp --trust");
        assert!(in_command(&cmd.acp()));
        assert!(!in_command("cursor-agent acp --trusted-folder"));
        let mut other = Cmd { program: "gemini".into(), args: "--acp".into() };
        assert!(!add_flag("gemini", &mut other));
        assert_eq!(other.args, "--acp");
    }
}
