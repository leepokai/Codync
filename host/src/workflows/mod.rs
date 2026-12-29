//! Workflows: a graph on this computer, its runs, and the steps that call bots.

mod agent;
pub(crate) mod definitions;
pub(crate) use store::migrate_files;
mod graph;
mod hooks;
mod limits;
mod model;
pub use model::RunStatus;
mod outline;
mod run;
mod schedule;
mod script;
mod script_child;
pub(crate) mod script_journal;
mod script_live;
mod script_run;
mod service;
pub(crate) mod slots;
mod source;
mod store;
mod tools;
mod upgrade;
mod walk;
pub(crate) use upgrade::migrate_scripts;

pub use agent::{begin as agent_begin, mark_started as agent_mark_started, session_slot};
pub use graph::{BotState, validate};
pub use hooks::receive as receive_hook;
pub use model::{Graph, Node, NodeKind, Point, TriggerKind, default_graph, field_str, new_id};
pub use outline::{EditMode, Outline, edit_mode, graph_from_outline, outline_of, reading_order, step_ranks};
pub use run::{STEP_NAMES, retry_one as retry_step};
pub use script_child::{ARG as SCRIPT_WORKER_ARG, worker as script_worker};
pub use service::{Workflows, clear_bot, restore, start, start_request, start_run};
pub use source::{SourceTarget, source_choices, source_target, with_source};
pub use store::{exists, published_hooks};
pub(crate) use tools::execute as execute_action;
pub use tools::{INSTRUCTIONS, call as tool_call, tools as tool_list};
