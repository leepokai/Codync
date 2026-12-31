//! What each kind of action does once allowed, from its payload alone: the handler that asked may be gone with its
//! host.

use crate::agent::bot::tool_label::ToolIcon;
use crate::hub::Hub;
use anyhow::Result;
use serde_json::Value;
use std::sync::Arc;

/// A kind of action (the row's `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    DevServer,
    CreateBot,
    UpdateBot,
    SaveWorkflow,
    CreateWorkflow,
    RunWorkflow,
    /// Another computer's bot asked for a grant here (`remote_work::requests`).
    RemoteGrant,
    /// Another of the user's computers asked to have a bot of this one in its group (`chat::group::across`).
    GroupJoin,
}

const ALL: [Kind; 8] = [
    Kind::DevServer,
    Kind::CreateBot,
    Kind::UpdateBot,
    Kind::SaveWorkflow,
    Kind::CreateWorkflow,
    Kind::RunWorkflow,
    Kind::RemoteGrant,
    Kind::GroupJoin,
];

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DevServer => "devServer",
            Self::CreateBot => "createBot",
            Self::UpdateBot => "updateBot",
            Self::SaveWorkflow => "saveWorkflow",
            Self::CreateWorkflow => "createWorkflow",
            Self::RunWorkflow => "runWorkflow",
            Self::RemoteGrant => "remoteGrant",
            Self::GroupJoin => "groupJoin",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// Whether another computer asks for it. No turn here does, so none ending takes it back, and nobody here waits on
    /// what it did.
    pub fn is_elsewheres(self) -> bool {
        matches!(self, Self::RemoteGrant | Self::GroupJoin)
    }

    /// The tool a bot asks for it with, its server first, and the symbol of what it acts on. A request from another
    /// computer comes from no tool here: it reads as what its bot will use, the `remote` tools.
    pub fn tool(self) -> (&'static str, &'static str, ToolIcon) {
        match self {
            Self::DevServer => ("chat", "start_dev_server", ToolIcon::DevServer),
            Self::CreateBot => ("manage", "create_bot", ToolIcon::Bot),
            Self::UpdateBot => ("manage", "update_bot", ToolIcon::Bot),
            Self::SaveWorkflow | Self::CreateWorkflow => ("workflows", "save_workflow", ToolIcon::Workflow),
            Self::RunWorkflow => ("workflows", "run_workflow", ToolIcon::Workflow),
            Self::RemoteGrant => ("remote", "remote_grant", ToolIcon::Computer),
            Self::GroupJoin => ("chat", "group_join", ToolIcon::Bot),
        }
    }
}

/// Whether `kind`, a row's, is something another computer asks for ([`Kind::is_elsewheres`]).
pub fn is_request(kind: &str) -> bool {
    Kind::parse(kind).is_some_and(Kind::is_elsewheres)
}

/// Waits, at host start, for what `kind` reads to be loaded: an approved start mustn't miss a server the last host
/// saved, which the dev servers read back in the background (`dev_servers::scan_loop`).
pub(super) async fn loaded(hub: &Hub, kind: Kind) {
    if kind == Kind::DevServer {
        hub.dev_servers.restored().await;
    }
}

/// Does `kind` with `payload` (`carded`: the user allowed it on a card).
pub(super) async fn run(hub: &Arc<Hub>, kind: Kind, payload: &Value, carded: bool) -> Result<Value> {
    match kind {
        Kind::DevServer => crate::dev_servers::execute_start(hub, payload, carded).await,
        Kind::CreateBot => crate::chat::manage::execute_create(hub, payload).await,
        Kind::UpdateBot => crate::chat::manage::execute_update(hub, payload).await,
        Kind::SaveWorkflow | Kind::CreateWorkflow | Kind::RunWorkflow => {
            if kind == Kind::RunWorkflow {
                crate::workflows::task::recheck(hub, payload).await?;
            }
            crate::workflows::execute_action(hub, kind, payload)
        }
        Kind::RemoteGrant => crate::remote_work::requests::execute(hub, payload),
        Kind::GroupJoin => crate::chat::group::across::join(hub, payload),
    }
}

/// A host found `kind` executing when the last one stopped: what it did, where that can be told by its key; none
/// where it can't (decision 3: it fails, never runs again by itself).
pub(super) async fn check(hub: &Arc<Hub>, kind: Kind, payload: &Value) -> Option<Result<Value>> {
    match kind {
        Kind::DevServer => crate::dev_servers::check_start(hub, payload).await,
        Kind::CreateBot => crate::chat::manage::check_create(hub, payload),
        // A run's request key makes starting it again the same run.
        Kind::RunWorkflow => Some(run(hub, kind, payload, true).await),
        // Setting a grant again sets the same grant.
        Kind::RemoteGrant => Some(crate::remote_work::requests::execute(hub, payload)),
        // A bot that is in it already stays in it.
        Kind::GroupJoin => Some(crate::chat::group::across::join(hub, payload)),
        Kind::UpdateBot | Kind::SaveWorkflow | Kind::CreateWorkflow => None,
    }
}
