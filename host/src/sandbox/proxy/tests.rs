use super::*;
use crate::agent::bot::Cmd;
use crate::chat::calls::context::tests::{bot, hub};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A bot on `network` with `domains`, and its gate, whose agent has no hosts of its own but `model.example`.
fn gate(network: Network, domains: &[&str]) -> Arc<Gate> {
    let hub = hub();
    let mut cfg = bot("b1", "Shop", "/nowhere");
    cfg.sandbox.network = network;
    cfg.sandbox.domains = domains.iter().map(|d| checked(d).unwrap()).collect();
    hub.store.save_bot(&cfg).unwrap();
    Arc::new(Gate {
        bot: cfg.id.clone(),
        owner: cfg.id,
        agent: cfg.backend,
        hub,
        network,
        ports: vec![4777],
        reach: Reach {
            hosts: vec!["model.example"],
            telemetry: vec!["*.sentry.io"],
            endpoints: vec![Endpoint { host: "10.0.0.9".into(), port: 8000 }],
        },
        upstream: None,
        answers: Arc::default(),
        told: Mutex::default(),
    })
}

fn says(gate: &Gate, host: &str, port: u16) -> String {
    match gate.verdict(host, port) {
        Verdict::Open(open) => format!("{open:?}"),
        Verdict::Blocked(why) => format!("{why:?}"),
        Verdict::Unlisted => "ask".into(),
    }
}

#[tokio::test]
async fn an_allowlist_opens_the_model_and_what_is_listed_and_asks_about_the_rest() {
    let gate = gate(Network::Allowlist, &["registry.npmjs.org", "*.github.com", "192.168.1.5"]);
    for (host, port, wanted) in [
        ("model.example", 443, "Out"),
        ("registry.npmjs.org", 443, "Out"),
        ("api.github.com", 22, "Out"),
        ("github.com", 443, "ask"),
        ("evil.net", 443, "ask"),
        ("1.1.1.1", 443, "ask"),
        ("x.sentry.io", 443, "Telemetry"),
        ("192.168.1.5", 80, "Named"),
        ("192.168.1.6", 80, "Private"),
        ("169.254.169.254", 80, "Private"),
        ("10.0.0.9", 8000, "Named"),
        ("10.0.0.9", 22, "Private"),
        ("localhost", 4777, "Here"),
        ("127.0.0.1", 5432, "Local"),
        ("::1", 5432, "Local"),
        ("::ffff:127.0.0.1", 5432, "Local"),
    ] {
        assert_eq!(says(&gate, host, port), wanted, "{host}:{port}");
    }
}

#[tokio::test]
async fn model_only_never_asks_and_forgets_what_was_allowed_before() {
    let gate = gate(Network::ModelOnly, &["registry.npmjs.org"]);
    gate.answers.answer("a.com", Answer::Conversation);
    assert_eq!(says(&gate, "model.example", 443), "Out");
    for host in ["registry.npmjs.org", "a.com", "evil.net"] {
        assert_eq!(says(&gate, host, 443), "ModelOnly", "{host}");
    }
}

#[tokio::test]
async fn a_domain_added_or_removed_counts_at_once() {
    let gate = gate(Network::Allowlist, &[]);
    let mut cfg = gate.hub.store.bot("b1").unwrap().unwrap().config;
    crate::sandbox::add_domain(&gate.hub, &cfg, "a.com").unwrap();
    assert_eq!(says(&gate, "a.com", 443), "Out");
    cfg.sandbox.domains.clear();
    gate.hub.store.save_bot(&cfg).unwrap();
    assert_eq!(says(&gate, "a.com", 443), "ask");
}

/// Serves `gate` on a port of its own.
async fn serve(gate: &Arc<Gate>) -> (Proxy, u16) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(gate.clone().serve(listener)).abort_handle();
    (Proxy { port, ports: vec![port], task }, port)
}

/// What the proxy on `port` answers `request` with, to the end.
async fn send(port: u16, request: &str) -> String {
    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).await.unwrap();
    answer
}

#[tokio::test]
async fn a_name_that_leads_into_this_computer_is_refused_though_it_is_listed() {
    let gate = gate(Network::Allowlist, &[]);
    // Whatever the resolver says: the address is what's checked.
    let blocked = gate.connect("localhost", 80, Open::Out).await.unwrap();
    assert_eq!(blocked.err(), Some(Blocked::Private));
}

/// A gate to a server of this computer, which answers with the first line it is asked, and the server's port.
async fn gate_to_a_server() -> (Gate, u16) {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let there = server.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = server.accept().await {
            let mut asked = vec![0; 1024];
            let n = client.read(&mut asked).await.unwrap();
            let line = String::from_utf8_lossy(&asked[..n]).lines().next().unwrap_or_default().to_owned();
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{line}", line.len());
            client.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    let mut gate = Arc::into_inner(gate(Network::ModelOnly, &[])).unwrap();
    gate.ports.push(there);
    (gate, there)
}

#[tokio::test]
async fn a_listed_port_of_this_computer_answers_through_the_proxy_and_another_doesnt() {
    let (gate, there) = gate_to_a_server().await;
    let (_proxy, port) = serve(&Arc::new(gate)).await;
    let answer = send(port, &format!("GET http://127.0.0.1:{there}/a HTTP/1.1\r\n\r\n")).await;
    assert!(answer.ends_with("GET /a HTTP/1.1"), "{answer}");
    let tunnel = send(port, &format!("CONNECT localhost:{there} HTTP/1.1\r\n\r\nGET /b HTTP/1.1\r\n\r\n")).await;
    assert!(tunnel.starts_with("HTTP/1.1 200") && tunnel.ends_with("GET /b HTTP/1.1"), "{tunnel}");
    let blocked = send(port, "CONNECT localhost:1 HTTP/1.1\r\n\r\n").await;
    assert!(blocked.starts_with("HTTP/1.1 403") && blocked.contains("port 1 of this computer"), "{blocked}");
    assert!(send(port, "GET / HTTP/1.1\r\nHost: evil.net\r\n\r\n").await.starts_with("HTTP/1.1 400"));
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_programs_of_this_user_get_through_the_proxy() {
    let Some(other) = common::as_another_user("curl") else { return };
    let (gate, there) = gate_to_a_server().await;
    let (_proxy, port) = serve(&Arc::new(gate)).await;
    let (proxy, url) = (format!("http://127.0.0.1:{port}"), format!("http://127.0.0.1:{there}/a"));
    let said = async |curl: std::process::Command| {
        let mut curl = tokio::process::Command::from(curl);
        let out = curl.args(["-s", "--noproxy", "", "--proxy", &proxy, &url]).output().await.expect("curl runs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(said(std::process::Command::new("curl")).await, "GET /a HTTP/1.1");
    assert!(!said(other).await.contains("GET /a"), "another user's program reached the server");
}

#[tokio::test]
async fn a_program_that_hung_up_counts_as_nobodys() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    drop(TcpStream::connect(listener.local_addr().unwrap()).await.unwrap());
    let (client, _) = listener.accept().await.unwrap();
    client.readable().await.unwrap();
    let gate = gate(Network::ModelOnly, &[]);
    // Windows still names the program that made it: there its request is read, and the end of it is an error.
    drop(gate.handle(client).await);
    assert!(gate.told.locked().is_empty());
}

#[tokio::test]
async fn an_unlisted_domain_waits_for_its_one_card_and_ends_with_the_turn() {
    let gate = gate(Network::Allowlist, &[]);
    let mut cmds = gate.hub.attach_bot_for_test("b1");
    let (_proxy, port) = serve(&gate).await;
    let request = "CONNECT evil.net:443 HTTP/1.1\r\n\r\n";
    assert!(send(port, request).await.contains("isn't one of the domains"), "no turn: refused without a card");
    assert!(cmds.try_recv().is_err());

    gate.answers.turn_began();
    let (one, two) = (tokio::spawn(send(port, request)), tokio::spawn(send(port, request)));
    let Some(Cmd::ReachHost { host }) = cmds.recv().await else { panic!("a card") };
    assert_eq!(host, "evil.net");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!one.is_finished() && !two.is_finished(), "held, not refused");
    gate.answers.answer("evil.net", Answer::Deny);
    assert!(one.await.unwrap().contains("the user denied it") && two.await.unwrap().contains("the user denied it"));
    assert!(send(port, request).await.contains("the user denied it"), "a retry doesn't ask again");
    assert!(cmds.try_recv().is_err(), "one card for them all");

    let waits = tokio::spawn(send(port, "CONNECT other.net:443 HTTP/1.1\r\n\r\n"));
    cmds.recv().await.expect("its card");
    gate.answers.turn_ended();
    assert!(waits.await.unwrap().starts_with("HTTP/1.1 403"));
}

#[tokio::test]
async fn what_leaves_goes_on_through_the_users_own_proxy() {
    let upstream = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let there = upstream.local_addr().unwrap().port();
    let asked = tokio::spawn(async move {
        let (mut client, _) = upstream.accept().await.unwrap();
        let mut head = vec![0; 1024];
        let n = client.read(&mut head).await.unwrap();
        client.write_all(b"HTTP/1.1 200 OK\r\n\r\nthrough").await.unwrap();
        String::from_utf8_lossy(&head[..n]).into_owned()
    });
    let mut behind = Arc::into_inner(gate(Network::ModelOnly, &[])).unwrap();
    behind.upstream = Some(format!("http://me:p%40ss@127.0.0.1:{there}").parse().unwrap());
    // Named by the bot's own list of hosts, resolved only by the proxy in front.
    let (_proxy, port) = serve(&Arc::new(behind)).await;
    let answer = send(port, "CONNECT model.example:443 HTTP/1.1\r\n\r\n").await;
    assert!(answer.ends_with("through"), "{answer}");
    let asked = asked.await.unwrap();
    assert!(asked.starts_with("CONNECT model.example:443"), "{asked}");
    assert!(asked.contains(&format!("Basic {}", STANDARD.encode("me:p@ss"))), "{asked}");
}

#[tokio::test]
async fn a_dropped_proxy_ends_with_everything_it_carries() {
    let gate = gate(Network::Allowlist, &[]);
    let _cmds = gate.hub.attach_bot_for_test("b1");
    gate.answers.turn_began();
    let (proxy, port) = serve(&gate).await;
    let held = tokio::spawn(async move {
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        client.write_all(b"CONNECT evil.net:443 HTTP/1.1\r\n\r\n").await.unwrap();
        client.read(&mut [0; 16]).await.unwrap_or(0)
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(proxy);
    assert_eq!(held.await.unwrap(), 0);
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err());
}

#[tokio::test]
async fn an_agents_programs_are_pointed_at_it_whatever_they_had() {
    let gate = gate(Network::Allowlist, &[]);
    let (proxy, port) = serve(&gate).await;
    let mut env = vec![("https_proxy".to_owned(), "http://old:1".to_owned()), ("KEEP".to_owned(), "1".to_owned())];
    proxy.point(&mut env);
    let of = |name: &str| env.iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    assert_eq!(of("https_proxy"), [format!("http://127.0.0.1:{port}")]);
    assert_eq!(of("NO_PROXY"), ["localhost,127.0.0.1,::1"]);
    assert_eq!(of("KEEP"), ["1"]);
}
