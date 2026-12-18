//! What each kind of action does once allowed, from its payload alone: the handler that asked may be gone with its
//! host.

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
}

const ALL: [Kind; 6] =
    [Kind::DevServer, Kind::CreateBot, Kind::UpdateBot, Kind::SaveWorkflow, Kind::CreateWorkflow, Kind::RunWorkflow];

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DevServer => "devServer",
            Self::CreateBot => "createBot",
            Self::UpdateBot => "updateBot",
            Self::SaveWorkflow => "saveWorkflow",
            Self::CreateWorkflow => "createWorkflow",
            Self::RunWorkflow => "runWorkflow",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

/// Does `kind` with `payload` (`carded`: the user allowed it on a card).
pub(super) async fn run(hub: &Arc<Hub>, kind: Kind, payload: &Value, carded: bool) -> Result<Value> {
    match kind {
        Kind::DevServer => crate::dev_servers::execute_start(hub, payload, carded).await,
        Kind::CreateBot => crate::chat::manage::execute_create(hub, payload).await,
        Kind::UpdateBot => crate::chat::manage::execute_update(hub, payload).await,
        Kind::SaveWorkflow | Kind::CreateWorkflow | Kind::RunWorkflow => {
            crate::workflows::execute_action(hub, kind, payload)
        }
    }
}

/// A host found `kind` executing when the last one stopped: what it did, where that can be told by its key; none
/// where it can't (decision 3: it fails, never runs again by itself).
pub(super) async fn check(hub: &Arc<Hub>, kind: Kind, payload: &Value) -> Option<Result<Value>> {
    match kind {
        Kind::DevServer => crate::dev_servers::check_start(hub, payload).await,
        Kind::CreateBot => crate::chat::manage::check_create(hub, payload),
        // A run's request key makes starting it again the same run.
        Kind::RunWorkflow => Some(crate::workflows::execute_action(hub, kind, payload)),
        Kind::UpdateBot | Kind::SaveWorkflow | Kind::CreateWorkflow => None,
    }
}
