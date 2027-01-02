//! The only way out of a sandboxed agent whose bot's network is limited (`Sandbox::network`): the kernel lets it connect
//! to nothing but a few ports of this computer (`codync_sandbox::Network::Ports`), and this proxy listens on one of
//! them. It connects for the agent where that is allowed, looks names up itself, and holds a connection to a domain the
//! user hasn't listed while a card asks them ([`Answers`]).
//!
//! One proxy per started agent, on a port of its own; it ends when dropped, and everything it carries with it. What it
//! passes on goes out as its user's, so it serves only the programs that user runs.

mod answers;
mod rules;
mod wire;

pub(crate) use answers::{Answer, Answers};
pub(crate) use rules::checked;

use super::setting::Network;
use crate::LockExt;
use crate::hub::Hub;
use crate::local_peer::made_by_ours;
use crate::store::BotConfig;
use answers::Asked;
use anyhow::{Context as _, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use codync_agent::network::{Endpoint, Reach};
use futures::FutureExt as _;
use socket2::SockRef;
use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::{AbortHandle, JoinSet};

/// Connections one agent has open at a time, held ones among them; more wait their turn.
const CONNECTIONS: usize = 256;

/// How long a program has to say what it wants, and a server to answer.
const PATIENCE: Duration = Duration::from_secs(30);

/// How a refusal starts.
const REFUSED: &str = "403 Blocked by Codync's sandbox";

/// Why a connection was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Blocked {
    /// The domain isn't on the bot's list, and no one could be asked.
    Allowlist,
    /// The user said no.
    Deny,
    /// The bot reaches only its model.
    ModelOnly,
    /// A port of this computer that isn't listed.
    Local,
    /// An address in the local network, or a name that leads to one.
    Private,
    /// The agent's own telemetry, which it works without.
    Telemetry,
    /// Another user of this computer runs the program.
    OtherUser,
}

impl Blocked {
    /// What the program, and so the agent, reads.
    fn why(self, host: &str, port: u16) -> String {
        match self {
            Self::Allowlist => format!(
                "Codync's sandbox blocked {host}: it isn't one of the domains this bot may reach. The user can add it \
                 in the bot's Sandbox settings."
            ),
            Self::Deny => format!("Codync's sandbox blocked {host}: the user denied it for this turn."),
            Self::ModelOnly => format!(
                "Codync's sandbox blocked {host}: the user lets this bot reach only its model. They can change that in \
                 the bot's Sandbox settings."
            ),
            Self::Local => format!(
                "Codync's sandbox blocked port {port} of this computer. The user can add it under local ports in the \
                 bot's Sandbox settings."
            ),
            Self::Private => format!(
                "Codync's sandbox blocked {host}: it is in the local network. The user can add its IP address in the \
                 bot's Sandbox settings."
            ),
            Self::Telemetry => format!("Codync's sandbox blocked {host}."),
            Self::OtherUser => "This is the proxy of Codync's sandbox, for the programs its own user runs.".into(),
        }
    }
}

/// Where an allowed connection may lead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// The internet.
    Out,
    /// Wherever the address is: the user named it.
    Named,
    /// This port of this computer.
    Here,
}

enum Verdict {
    Open(Open),
    Blocked(Blocked),
    /// Nobody said yet.
    Unlisted,
}

/// A running proxy.
pub(crate) struct Proxy {
    port: u16,
    ports: Vec<u16>,
    task: AbortHandle,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Proxy {
    /// Starts one for an agent of `cfg` with launch environment `env`, whose bot's network is `network` (not open).
    /// `answers`: the user's, for the agent of a conversation; one that nobody is asked for has empty ones.
    pub(crate) async fn start(
        hub: &Arc<Hub>,
        cfg: &BotConfig,
        (network, local_ports): (Network, &[u16]),
        env: &[(String, String)],
        answers: Arc<Answers>,
    ) -> Result<Self> {
        let (backend, launch) = (cfg.backend.clone(), env.to_vec());
        let (reach, upstream) = tokio::task::spawn_blocking(move || {
            (codync_agent::network::reach(&backend, &launch), codync_agent::proxy::upstream(&launch))
        })
        .await?;
        let mut ports = vec![hub.port];
        ports.extend(local_ports);
        ports.extend(reach.endpoints.iter().filter(|e| is_here(&e.host)).map(|e| e.port));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.context("the sandbox's proxy didn't start")?;
        let port = listener.local_addr()?.port();
        let gate = Arc::new(Gate {
            hub: hub.clone(),
            bot: cfg.id.clone(),
            owner: cfg.owner().to_owned(),
            agent: cfg.backend.clone(),
            network,
            ports: ports.clone(),
            reach,
            upstream,
            answers,
            told: Mutex::default(),
        });
        ports.push(port);
        ports.sort_unstable();
        ports.dedup();
        let task = tokio::spawn(gate.serve(listener)).abort_handle();
        Ok(Self { port, ports, task })
    }

    /// Every port of this computer the agent may connect to: this proxy's, the host's and the listed ones.
    pub(crate) fn ports(&self) -> Vec<u16> {
        self.ports.clone()
    }

    /// Points the programs started with `env` at this proxy. This computer stays direct: the kernel says which of its
    /// ports open.
    pub(crate) fn point(&self, env: &mut Vec<(String, String)>) {
        let proxy = format!("http://127.0.0.1:{}", self.port);
        let here = "localhost,127.0.0.1,::1";
        // `NODE_USE_ENV_PROXY`: Node's own `fetch` reads the variables only then.
        let both = [("HTTP_PROXY", proxy.as_str()), ("HTTPS_PROXY", &proxy), ("ALL_PROXY", &proxy), ("NO_PROXY", here)];
        let lower = both.map(|(name, value)| (name.to_lowercase(), value.to_owned()));
        let names =
            [("npm_config_proxy", proxy.as_str()), ("npm_config_https_proxy", &proxy), ("NODE_USE_ENV_PROXY", "1")];
        let set = both.into_iter().chain(names).map(|(name, value)| (name.to_owned(), value.to_owned())).chain(lower);
        for (name, value) in set {
            env.retain(|(n, _)| *n != name);
            env.push((name, value));
        }
    }
}

/// Whether `host` (as `rules::host` gives it) is this computer by its name or address.
fn is_here(host: &str) -> bool {
    rules::is_localhost(host) || host.parse().is_ok_and(|ip: IpAddr| ip.to_canonical().is_loopback())
}

/// What one proxy lets through.
struct Gate {
    hub: Arc<Hub>,
    bot: String,
    /// The bot whose list counts: a thread's bot.
    owner: String,
    /// The agent it runs, for the count of what is refused.
    agent: String,
    network: Network,
    ports: Vec<u16>,
    reach: Reach,
    /// The user's own proxy, which what leaves goes on through.
    upstream: Option<url::Url>,
    answers: Arc<Answers>,
    /// The refusals counted already, each once per domain.
    told: Mutex<BTreeSet<(Blocked, String)>>,
}

impl Gate {
    async fn serve(self: Arc<Self>, listener: TcpListener) {
        let free = Arc::new(Semaphore::new(CONNECTIONS));
        // Dropped with this task, which ends every connection.
        let mut open = JoinSet::new();
        loop {
            while open.try_join_next().is_some() {}
            let Ok(place) = free.clone().acquire_owned().await else { return };
            match listener.accept().await {
                Ok((client, _)) => {
                    let gate = self.clone();
                    open.spawn(async move {
                        let _place = place;
                        if let Err(e) = gate.handle(client).await {
                            tracing::debug!(error = format!("{e:#}"), "a sandboxed connection ended");
                        }
                    });
                }
                Err(e) => {
                    tracing::warn!(error = format!("{e:#}"), "the sandbox's proxy couldn't take a connection");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }

    async fn handle(&self, mut client: TcpStream) -> io::Result<()> {
        if !made_by_ours(&SockRef::from(&client)).await {
            if gone(&client).now_or_never().is_some() {
                // It hung up meanwhile, whoever's it was.
                return Ok(());
            }
            // Before it says where to, so without a name: once per agent, however often it calls.
            self.count(Blocked::OtherUser, "");
            return wire::refuse(&mut client, REFUSED, &Blocked::OtherUser.why("", 0)).await;
        }
        let Some(request) = tokio::time::timeout(PATIENCE, wire::request(&mut client)).await?? else {
            return wire::refuse(&mut client, "400 Bad Request", "This is the proxy of Codync's sandbox.").await;
        };
        let (host, port) = (request.host.as_str(), request.port);
        let allowed = match self.verdict(host, port) {
            Verdict::Open(open) => Ok(open),
            Verdict::Blocked(why) => Err(why),
            Verdict::Unlisted => self.ask(&client, host).await.ok_or(io::ErrorKind::ConnectionAborted)?,
        };
        let server = match allowed {
            Ok(open) => tokio::time::timeout(PATIENCE, self.connect(host, port, open)).await?,
            Err(why) => Ok(Err(why)),
        };
        let mut server = match server {
            Ok(Ok(server)) => server,
            Ok(Err(why)) => {
                self.count(why, host);
                return wire::refuse(&mut client, REFUSED, &why.why(host, port)).await;
            }
            Err(e) => {
                let why = format!("Codync's sandbox couldn't connect to {host}:{port}: {e}");
                return wire::refuse(&mut client, "502 Bad Gateway", &why).await;
            }
        };
        if request.tunnel {
            wire::opened(&mut client).await?;
        }
        server.write_all(&request.opening).await?;
        tokio::io::copy_bidirectional(&mut client, &mut server).await.map(drop)
    }

    fn verdict(&self, host: &str, port: u16) -> Verdict {
        if is_here(host) {
            return if self.ports.contains(&port) {
                Verdict::Open(Open::Here)
            } else {
                Verdict::Blocked(Blocked::Local)
            };
        }
        if self.reach.endpoints.contains(&Endpoint { host: host.to_owned(), port }) {
            return Verdict::Open(Open::Named);
        }
        let any = |patterns: &[&str]| patterns.iter().any(|pattern| rules::matches(pattern, host));
        if any(&self.reach.hosts) {
            return Verdict::Open(Open::Out);
        }
        // A model-only bot's answers from before it was one don't count.
        if self.network == Network::ModelOnly {
            return Verdict::Blocked(if any(&self.reach.telemetry) { Blocked::Telemetry } else { Blocked::ModelOnly });
        }
        // Read for each connection, so a domain added or removed counts at once.
        let listed = self.hub.store.bot(&self.owner).ok().flatten().map(|row| row.config.sandbox.domains);
        if listed.unwrap_or_default().iter().any(|pattern| rules::matches(pattern, host)) {
            // Only an address itself names a place in the local network: a name leads wherever its owner points it.
            let address = host.parse::<IpAddr>().is_ok();
            return Verdict::Open(if address { Open::Named } else { Open::Out });
        }
        match self.answers.standing(host) {
            Some(true) => Verdict::Open(Open::Out),
            Some(false) => Verdict::Blocked(Blocked::Deny),
            None if any(&self.reach.telemetry) => Verdict::Blocked(Blocked::Telemetry),
            None if host.parse().is_ok_and(|ip| !rules::is_public(ip)) => Verdict::Blocked(Blocked::Private),
            None => Verdict::Unlisted,
        }
    }

    /// Holds `client`'s connection until the user answers the card about `host`; none when the program gives up first
    /// (the card stays).
    async fn ask(&self, client: &TcpStream, host: &str) -> Option<Result<Open, Blocked>> {
        let mut answer = match self.answers.ask(host) {
            Asked::Nobody => return Some(Err(Blocked::Allowlist)),
            Asked::Waiting(answer) => answer,
            Asked::First(answer) => {
                let show = crate::agent::bot::Cmd::ReachHost { host: host.to_owned() };
                if self.hub.send_cmd(&self.bot, show).is_err() {
                    self.answers.answer(host, Answer::Deny);
                    return Some(Err(Blocked::Allowlist));
                }
                answer
            }
        };
        let allowed = tokio::select! {
            answered = answer.wait_for(Option::is_some) => answered.is_ok_and(|allowed| *allowed == Some(true)),
            () = gone(client) => return None,
        };
        Some(if allowed { Ok(Open::Out) } else { Err(Blocked::Deny) })
    }

    /// Connects to `host`, to an address that was checked: a name is looked up once, here, so it can't lead elsewhere
    /// between the check and the connection.
    async fn connect(&self, host: &str, port: u16, open: Open) -> io::Result<Result<TcpStream, Blocked>> {
        if open == Open::Here {
            return TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.map(Ok);
        }
        let found = tokio::net::lookup_host((host, port)).await.map(Iterator::collect::<Vec<SocketAddr>>);
        let reachable = |at: &SocketAddr| open == Open::Named || rules::is_public(at.ip());
        // A name the user's own proxy resolves may mean nothing here; one that leads into the local network stays out.
        if let Ok(found) = &found
            && !found.is_empty()
            && !found.iter().any(reachable)
        {
            return Ok(Err(Blocked::Private));
        }
        let inside = found.as_ref().is_ok_and(|found| found.iter().any(|at| !rules::is_public(at.ip())));
        if let Some(upstream) = self.upstream.as_ref().filter(|_| !inside) {
            return self.through(upstream, host, port).await.map(Ok);
        }
        let mut last = io::Error::from(io::ErrorKind::NotFound);
        for at in found?.into_iter().filter(reachable) {
            match TcpStream::connect(at).await {
                Ok(server) => return Ok(Ok(server)),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// [`Self::connect`] through the user's own proxy.
    async fn through(&self, upstream: &url::Url, host: &str, port: u16) -> io::Result<TcpStream> {
        let at = (upstream.host_str().unwrap_or_default(), upstream.port_or_known_default().unwrap_or(80));
        let mut server = TcpStream::connect(at).await?;
        let login = (!upstream.username().is_empty()).then(|| {
            let plain = |text: &str| percent_encoding::percent_decode_str(text).decode_utf8_lossy().into_owned();
            let login = format!("{}:{}", plain(upstream.username()), plain(upstream.password().unwrap_or_default()));
            format!("Basic {}", STANDARD.encode(login))
        });
        wire::tunnel(&mut server, host, port, login.as_deref()).await?;
        Ok(server)
    }

    /// Counts a refusal, once per domain and reason, never with the domain.
    fn count(&self, why: Blocked, host: &str) {
        if why != Blocked::Telemetry && self.told.locked().insert((why, host.to_owned())) {
            tracing::info!(bot = %self.bot, host, ?why, "the sandbox blocked a connection");
            crate::analytics::sandbox_network_blocked(&self.hub, &self.agent, why);
        }
    }
}

/// Ends when the program at the other end of `client` closes it; what it sends before its answer is left to read.
async fn gone(client: &TcpStream) {
    let mut byte = [0];
    if let Ok(1..) = client.peek(&mut byte).await {
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests;
