//! Pi's dynamic project resources travel only to the chat's Pi extension.
//! Never trust the bot folder, copy credentials into it or inject into a task's native project.

use super::links::{self, Planned, Status};
use crate::LockExt;
use crate::agent::auth;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use codync_agent::pi::project::{self, Servers};
use codync_agent::project_config::{Category, Kind};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Resources {
    skills: Vec<PathBuf>,
    prompts: Vec<PathBuf>,
    servers: Servers,
    blocked: bool,
}

fn home(store: &Store, cfg: &BotConfig) -> Option<PathBuf> {
    let saved = auth::launch_value(store, "pi", cfg.login_profile.as_deref(), "PI_CODING_AGENT_DIR").ok()?;
    project::agent_dir(saved.map(PathBuf::from)).filter(|path| path.is_absolute())
}

pub(super) fn resources(store: &Store, cfg: &BotConfig, dir: &Path, planned: &[Planned]) -> Resources {
    let mut out = Resources::default();
    if cfg.backend != "pi" || !planned.iter().any(|p| p.found.via_pi()) {
        return out;
    }
    let Ok(dir) = dunce::canonicalize(dir) else {
        out.blocked = true;
        return out;
    };
    let Some(home) = home(store, cfg).filter(|home| project::trusted(home, &dir)) else {
        out.blocked = true;
        return out;
    };
    for p in planned.iter().filter(|p| p.found.via_pi() && p.status != Status::Kept) {
        match p.found.item.category {
            Category::Skills => out.skills.push(p.found.source(&dir)),
            Category::Commands => out.prompts.push(p.found.source(&dir)),
            Category::Mcp => {
                let taken =
                    crate::mcp::BUILTIN_SERVERS.iter().map(|s| (*s).to_owned()).chain(cfg.connectors.iter().cloned());
                out.servers = project::servers(&dir, Path::new(&cfg.cwd), &home, taken);
            }
            _ => {}
        }
    }
    out
}

/// The existing untrusted label is specific to Codex. All clients show a file error with its remedy.
pub(super) fn describe(file: &mut Value, p: &Planned, resources: &Resources) {
    if !p.found.via_pi() || p.status == Status::Kept {
        return;
    }
    if resources.blocked {
        file["status"] = "failed".into();
        file["error"] = "Open this project in Pi and trust it to use its skills, prompts and servers.".into();
    } else if p.found.item.kind == Kind::McpServers {
        file["servers"] = json!(resources.servers.names);
        if let Some(error) = resources.servers.error {
            file["error"] = error.into();
            if resources.servers.names.is_empty() {
                file["status"] = "failed".into();
            }
        }
    }
}

pub(crate) struct Launch {
    pub payload: String,
    pub stamp: String,
    outcome: &'static str,
}

impl Launch {
    pub fn report(&self, hub: &Hub) {
        analytics::capture(hub, Event::PiProjectSettings, Map::from_iter([("outcome".into(), self.outcome.into())]));
    }
}

/// Recheck trust at every turn. The launch data lives in the process, so a changed decision or
/// project must also retire a warm pi-acp process. Only a digest stays on the connection.
pub(crate) async fn launch(hub: &std::sync::Arc<Hub>, cfg: &BotConfig) -> anyhow::Result<Option<Launch>> {
    if cfg.backend != "pi" || cfg.plan || super::linked(cfg).is_none() {
        return Ok(None);
    }
    let (hub, cfg) = (hub.clone(), cfg.clone());
    tokio::task::spawn_blocking(move || {
        let lock = hub.project_settings.lock(&cfg.id);
        let _guard = lock.locked();
        let project = super::linked(&cfg)?;
        let current = hub.store.bot(&cfg.id).ok().flatten().filter(|row| !row.deleted)?;
        if super::linked(&current.config) != Some(project) {
            return None;
        }
        let plan = links::plan(Path::new(&cfg.cwd), Path::new(project), &links::load(&cfg.id), "pi");
        let resources = resources(&hub.store, &cfg, Path::new(project), &plan);
        Some(resources.launch(project))
    })
    .await
    .map_err(Into::into)
}

impl Resources {
    fn launch(self, project: &str) -> Launch {
        let outcome = if self.blocked {
            "untrusted"
        } else if self.servers.error.is_some() {
            "invalid"
        } else {
            "ready"
        };
        let payload = json!({
            "skillPaths": self.skills, "promptPaths": self.prompts, "servers": self.servers.configs,
        })
        .to_string();
        let stamp = crate::update::release::sha256(format!("{project}\0{outcome}\0{payload}").as_bytes());
        Launch { payload, stamp, outcome }
    }
}
