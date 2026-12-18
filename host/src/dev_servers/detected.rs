//! Servers a bot left running through its own shell. They can't leave the agent's tree (a job on Windows holds them,
//! and on Unix a started process has no new parent to go to), so they only show, marked as stopping with the bot.

use super::ports::{self, Listening, Port};
use super::{Status, View, platform, report};
use crate::LockExt;
use crate::analytics::Event;
use crate::hub::Hub;
use anyhow::{Context, Result, bail};
use codync_agent::acp::Acp;
use codync_agent::backends;
use codync_agent::process::{self, JobProcess, program_name};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

const ID_PREFIX: &str = "detected:";
/// Above this is where systems pick a port for whoever asks for any: an agent's own callback or inspector, not a
/// server someone would open.
// ponytail: guesses by range; ask agents what they listen on if a real server sits above it.
const HIGHEST_PORT: u16 = 32767;
/// What launches an agent and runs servers just as well, so its name says nothing about the agent.
const RUNTIMES: [&str; 20] = [
    "node",
    "npx",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "bunx",
    "deno",
    "python",
    "python3",
    "uv",
    "uvx",
    "ruby",
    "java",
    "sh",
    "bash",
    "zsh",
    "cmd",
    "powershell",
    "pwsh",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    /// Everything holding its sockets, lowest first (a pre-fork server has several); the first names it.
    pub pids: Vec<u32>,
    pub name: String,
    pub sockets: Vec<SocketAddr>,
    pub ports: Vec<Port>,
}

impl Detected {
    pub(super) fn view(&self) -> View {
        View {
            id: format!("{ID_PREFIX}{}", self.pids[0]),
            name: self.name.clone(),
            command: self.name.clone(),
            folder: None,
            status: Status::Running,
            ports: self.ports.clone(),
            started_at: None,
            exit_code: None,
            managed: false,
        }
    }
}

/// An agent to look under.
pub struct RunningAgent {
    pub bot: String,
    pub acp: Arc<Acp>,
    pub programs: Vec<String>,
}

/// The names an agent's own processes go by: its harness's CLIs and the program its command line runs. They can listen
/// below [`HIGHEST_PORT`] (`opencode acp` does) and stay running under a wrapper script or `cmd`.
pub fn agent_programs(backend: &str, command: &str) -> Vec<String> {
    let mut programs: Vec<String> = backends::bins(backend).iter().map(|bin| (*bin).to_owned()).collect();
    let name = plain_name(first_word(command));
    let says_nothing = name.is_empty() || RUNTIMES.contains(&name) || name.starts_with("python");
    if !says_nothing && !programs.iter().any(|program| program == name) {
        programs.push(name.to_owned());
    }
    programs
}

/// The command line's program, past any leading `KEY=value`, without its quotes.
fn first_word(command: &str) -> &str {
    let mut rest = command.trim_start();
    loop {
        if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '\'' | '"')) {
            return rest[1..].split(quote).next().unwrap_or_default();
        }
        let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        if after.is_empty() || !word.contains('=') {
            return word;
        }
        rest = after.trim_start();
    }
}

/// A program's name without its folder or Windows' extension.
fn plain_name(program: &str) -> &str {
    let name = program_name(program);
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name)
}

/// Ends a detected server of `bot` named by `id`. False when `id` isn't one, so it's a server of the host's own.
pub async fn stop(hub: &Hub, bot: &str, id: &str) -> Result<bool> {
    let Some(first) = id.strip_prefix(ID_PREFIX) else { return Ok(false) };
    let first: u32 = first.parse()?;
    // The last scan can be seconds old and a pid gets reused, so only what's in the agent's tree right now. Read before
    // its row goes: a failed read or a request that goes away leaves it listed. With no agent, its tree ended with it.
    let mut tree = Vec::new();
    for agent in hub.dev_servers.agents_running().iter().filter(|agent| agent.bot == bot) {
        tree.extend(agent_tree(agent).await.context("couldn't check the agent's processes")?);
    }
    let server = hub.dev_servers.detected.locked().get_mut(bot).and_then(|servers| {
        let at = servers.iter().position(|server| server.pids[0] == first)?;
        Some(servers.remove(at))
    });
    let Some(server) = server else { bail!("unknown dev server") };
    for pid in still_in_tree(&server.pids, &tree) {
        platform::end_process(pid);
    }
    hub.emit_bot(bot);
    Ok(true)
}

/// Those of `pids` the agent's tree still holds.
pub(super) fn still_in_tree(pids: &[u32], tree: &[JobProcess]) -> Vec<u32> {
    pids.iter().copied().filter(|pid| tree.iter().any(|process| process.pid == *pid)).collect()
}

/// Finds what each bot's agent left listening, and tells clients when that changed. `moved`: this computer's addresses
/// changed, so the ones worked out before no longer hold.
pub async fn scan(hub: &Hub, agents: &[RunningAgent], listening: &[Listening], moved: bool) {
    let Some(own_program) = own_program() else { return };
    let Some(trees) = agent_trees(agents).await else { return };
    let mut found: HashMap<String, Vec<Detected>> = HashMap::new();
    for (agent, tree) in agents.iter().zip(&trees) {
        let known = hub.dev_servers.detected.locked().get(&agent.bot).cloned().unwrap_or_default();
        let mut servers = servers_in(tree, &own_program, &agent.programs, listening);
        for server in &mut servers {
            let same = known.iter().find(|before| before.sockets == server.sockets).filter(|_| !moved);
            server.ports = if let Some(before) = same {
                before.ports.clone()
            } else {
                let sockets = server.sockets.clone();
                tokio::task::spawn_blocking(move || ports::urls(&sockets)).await.unwrap_or_default()
            };
        }
        if !servers.is_empty() {
            // A bot's agent and its threads' agents share one list.
            found.entry(agent.bot.clone()).or_default().extend(servers);
        }
    }
    let (changed, new) = {
        let mut detected = hub.dev_servers.detected.locked();
        let changes = changes(&detected, &found);
        *detected = found;
        changes
    };
    for _ in 0..new {
        report(hub, Event::DevServerDetected, "kind", "shell");
    }
    for bot in changed {
        hub.emit_bot(&bot);
    }
}

/// How many of `agent`'s commands left a server listening, read now ([`commands_serving`]). Unsure counts as none.
pub(super) async fn serving_commands(agent: &RunningAgent) -> usize {
    let (Some(own_program), Ok(tree)) = (own_program(), agent_tree(agent).await) else { return 0 };
    let Ok(Ok(listening)) = tokio::task::spawn_blocking(ports::listening).await else { return 0 };
    let servers = servers_in(&tree, &own_program, &agent.programs, &listening);
    commands_serving(&tree, &agent.programs, &servers)
}

/// How many commands the agent ran hold `servers`: each server counts once under the outermost process above it that
/// the agent didn't start itself (its command's shell), so one command whose servers listen apart (a web and an API
/// server from one `npm run dev`) counts once.
pub(super) fn commands_serving(tree: &[JobProcess], programs: &[String], servers: &[Detected]) -> usize {
    let by_pid: HashMap<u32, &JobProcess> = tree.iter().map(|p| (p.pid, p)).collect();
    let is_agent = |p: &JobProcess| programs.iter().any(|own| plain_name(&p.name).eq_ignore_ascii_case(own));
    let command_of = |pid: u32| {
        let start = by_pid.get(&pid).copied()?;
        std::iter::successors(Some(start), |c| by_pid.get(&c.parent).copied().filter(|p| !is_agent(p)))
            .take(tree.len())
            .last()
            .map(|c| c.pid)
    };
    let mut commands: Vec<u32> =
        servers.iter().filter_map(|s| s.pids.first().and_then(|pid| command_of(*pid))).collect();
    commands.sort_unstable();
    commands.dedup();
    commands.len()
}

/// A failed reopen must not end a shell server in the Windows job.
#[cfg(windows)]
pub(crate) async fn agent_blocks_reopen(acp: &Acp, backend: &str, command: &str) -> Result<bool> {
    let own_program = own_program().context("couldn't identify the host program")?;
    let programs = agent_programs(backend, command);
    let (own_program, programs) = (own_program.as_str(), programs.as_slice());
    retry_reopen_scan(move || async move {
        let listening = tokio::task::spawn_blocking(ports::listening)
            .await
            .context("couldn't join the listening port scan")?
            .context("couldn't read listening ports")?;
        let tree = acp.job_processes().await.context("couldn't read the agent's process list")?;
        Ok(shell_server_blocks_reopen(&tree, own_program, programs, &listening, acp.pid(), command))
    })
    .await
}

#[cfg(any(windows, test))]
async fn retry_reopen_scan<F>(scan: impl Fn() -> F + Send) -> Result<bool>
where
    F: Future<Output = Result<bool>> + Send,
{
    match scan().await {
        Ok(blocks_reopen) => Ok(blocks_reopen),
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "retrying a failed shell server check before restarting the agent"
            );
            scan().await
        }
    }
}

#[cfg(any(windows, test))]
pub(super) fn shell_server_blocks_reopen(
    tree: &[JobProcess],
    own_program: &str,
    programs: &[String],
    listening: &[Listening],
    launcher: Option<u32>,
    command: &str,
) -> bool {
    let foreground = launcher.and_then(|pid| foreground_pid(tree, pid, plain_name(first_word(command))));
    servers_in(tree, own_program, programs, listening)
        .iter()
        .flat_map(|server| &server.pids)
        .any(|&pid| Some(pid) != launcher && Some(pid) != foreground)
}

/// Follow an unambiguous cmd launch path to the configured program, not into that program's shell jobs.
#[cfg(any(windows, test))]
fn foreground_pid(tree: &[JobProcess], launcher: u32, program: &str) -> Option<u32> {
    let mut current = tree.iter().find(|p| p.pid == launcher)?;
    for _ in 0..tree.len() {
        let name = plain_name(&current.name);
        if name.eq_ignore_ascii_case(program) {
            return Some(current.pid);
        }
        if !name.eq_ignore_ascii_case("cmd") {
            return None;
        }
        let mut children =
            tree.iter().filter(|p| p.parent == current.pid && p.pid != current.pid && !process::is_console(p));
        let child = children.next()?;
        if children.next().is_some() {
            return None;
        }
        current = child;
    }
    None
}

fn own_program() -> Option<String> {
    std::env::current_exe().ok().and_then(|exe| Some(exe.file_name()?.to_str()?.to_owned()))
}

/// The bots whose list changed, and how many servers are new.
pub(super) fn changes(
    before: &HashMap<String, Vec<Detected>>,
    found: &HashMap<String, Vec<Detected>>,
) -> (Vec<String>, usize) {
    let mut bots: Vec<String> =
        found.iter().filter(|(bot, servers)| before.get(*bot) != Some(*servers)).map(|(bot, _)| bot.clone()).collect();
    bots.extend(before.keys().filter(|bot| !found.contains_key(*bot)).cloned());
    let is_new = |bot: &str, server: &Detected| {
        !before.get(bot).is_some_and(|known| known.iter().any(|known| known.pids[0] == server.pids[0]))
    };
    let new = found.iter().map(|(bot, servers)| servers.iter().filter(|server| is_new(bot, server)).count()).sum();
    (bots, new)
}

/// What in `tree` listens, one entry per server: processes that share a socket are one server, and neither Codync's
/// helpers nor the agent's own processes are one. Its addresses are worked out later.
pub(super) fn servers_in(
    tree: &[JobProcess],
    own_program: &str,
    programs: &[String],
    listening: &[Listening],
) -> Vec<Detected> {
    let is_ours = process::under_program(tree, own_program);
    let is_agent = |p: &JobProcess| programs.iter().any(|own| plain_name(&p.name).eq_ignore_ascii_case(own));
    let mut outside: Vec<u32> = tree.iter().filter(|p| !is_ours(p) && !is_agent(p)).map(|p| p.pid).collect();
    outside.sort_unstable();
    let mut servers: Vec<Detected> = Vec::new();
    for pid in outside {
        let sockets: Vec<SocketAddr> =
            ports::sockets_of(listening, &[pid]).into_iter().filter(|socket| socket.port() <= HIGHEST_PORT).collect();
        if sockets.is_empty() {
            continue;
        }
        let sharing = servers.iter_mut().find(|server| server.sockets.iter().any(|socket| sockets.contains(socket)));
        if let Some(server) = sharing {
            server.pids.push(pid);
            server.sockets.extend(sockets);
            server.sockets.sort();
            server.sockets.dedup();
        } else {
            let name = listening.iter().find(|l| l.pid == pid).map_or_else(String::new, |l| l.name.clone());
            servers.push(Detected { pids: vec![pid], name, sockets, ports: Vec::new() });
        }
    }
    servers
}

/// What each of `agents` started, without the agent itself, listed once per scan: `None` when that failed, so nothing
/// is taken to have ended.
#[cfg(unix)]
async fn agent_trees(agents: &[RunningAgent]) -> Option<Vec<Vec<JobProcess>>> {
    if agents.is_empty() {
        return Some(Vec::new());
    }
    let everything = process::list_processes()
        .await
        .inspect_err(|error| tracing::debug!(error = format!("{error:#}"), "couldn't list processes"))
        .ok()?;
    Some(agents.iter().map(|agent| started_by(agent, &everything)).collect())
}

/// What one agent started, for a stop: unlike a scan's read, a failed one is an error.
#[cfg(unix)]
async fn agent_tree(agent: &RunningAgent) -> Result<Vec<JobProcess>> {
    Ok(started_by(agent, &process::list_processes().await?))
}

#[cfg(unix)]
fn started_by(agent: &RunningAgent, everything: &[JobProcess]) -> Vec<JobProcess> {
    agent.acp.pid().map_or_else(Vec::new, |leader| process::descendants(everything, leader))
}

/// Everything in each of `agents`' jobs, its own processes too: [`servers_in`] leaves those out by name. A failed read
/// shows nothing.
#[cfg(windows)]
async fn agent_trees(agents: &[RunningAgent]) -> Option<Vec<Vec<JobProcess>>> {
    let mut trees = Vec::new();
    for agent in agents {
        trees.push(agent_tree(agent).await.unwrap_or_default());
    }
    Some(trees)
}

/// Everything in one agent's job, for a stop: unlike a scan's read, a failed one is an error.
#[cfg(windows)]
async fn agent_tree(agent: &RunningAgent) -> Result<Vec<JobProcess>> {
    agent.acp.job_processes().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    #[tokio::test]
    async fn reopening_retries_a_failed_server_scan_once() {
        tokio::spawn(async {
            let attempts = AtomicUsize::new(0);
            let found = retry_reopen_scan(|| async {
                if attempts.fetch_add(1, Relaxed) == 0 {
                    bail!("couldn't read listening ports");
                }
                Ok(true)
            })
            .await;
            assert!(found.unwrap());
            assert_eq!(attempts.load(Relaxed), 2);

            attempts.store(0, Relaxed);
            let unavailable = retry_reopen_scan(|| async {
                attempts.fetch_add(1, Relaxed);
                bail!("couldn't read the agent's process list");
            })
            .await;
            assert!(unavailable.is_err());
            assert_eq!(attempts.load(Relaxed), 2);

            attempts.store(0, Relaxed);
            let clear = retry_reopen_scan(|| async {
                attempts.fetch_add(1, Relaxed);
                Ok(false)
            })
            .await;
            assert!(!clear.unwrap());
            assert_eq!(attempts.load(Relaxed), 1);
        })
        .await
        .unwrap();
    }
}
