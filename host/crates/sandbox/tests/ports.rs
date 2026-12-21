//! A tree held to some localhost ports (`Network::Ports`) reaches those and nothing else, each way out tried for real.
//!
//! Its own `main`: under bubblewrap this program runs again inside the sandbox to open the ports
//! (`codync_sandbox::enter_relay`), which the test harness's can't. It answers cargo and nextest as one test.

#[cfg(unix)]
fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    match args.first() {
        #[cfg(target_os = "linux")]
        Some(first) if first == codync_sandbox::RELAY_ARG => {
            panic!("the relay failed: {}", codync_sandbox::enter_relay(&args[1..]))
        }
        Some(first) if first == unix::HELPER => unix::helper(&args[1..]),
        _ if has("--list") => {
            if !has("--ignored") {
                println!("only_the_listed_ports_are_reached: test");
            }
        }
        _ => unix::check(),
    }
}

#[cfg(not(unix))]
fn main() {
    assert!(codync_sandbox::ports_gap().is_some());
}

#[cfg(unix)]
mod unix {
    use codync_sandbox::{Backend, Network, Policy, backend, exec, ports_gap};
    use std::ffi::OsString;
    use std::io::{Read, Write};
    use std::net::{TcpListener, UdpSocket};
    use std::process::Command;
    use std::time::Duration;

    /// Runs this program as the helper an app puts in front of a tree: `<port> <script>`.
    pub const HELPER: &str = "ports-helper";

    pub fn helper(args: &[OsString]) {
        let port = args[0].to_str().and_then(|p| p.parse().ok()).expect("a port");
        let policy = Policy::read_only().network(Network::Ports(vec![port]));
        let error = exec(&policy, &["/usr/bin/perl".into(), "-e".into(), args[1].clone()]);
        eprintln!("exec failed: {} ({})", error, error.category());
        std::process::exit(126);
    }

    /// What perl `script` printed in a tree that may reach `port`.
    fn run(port: u16, script: &str) -> (Option<i32>, String) {
        let out = Command::new(std::env::current_exe().expect("this program"))
            .args([HELPER, &port.to_string(), script])
            .output()
            .expect("spawn");
        (out.status.code(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    /// A server that answers every connection with `said`, and its port.
    fn server(said: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        std::thread::spawn(move || {
            for mut client in listener.incoming().flatten() {
                let mut asked = [0u8; 5];
                let _ = client.read_exact(&mut asked);
                let _ = client.write_all(said.as_bytes());
            }
        });
        port
    }

    const CONNECT: &str = "use IO::Socket::INET; sub get { my $s = IO::Socket::INET->new(PeerAddr => $_[0], Timeout => 5) \
        or return 'refused'; print $s 'hello'; $s->flush; my $t = <$s>; return defined $t ? $t : 'closed' } $| = 1; ";

    pub fn check() {
        if let Some(gap) = ports_gap() {
            let wanted = std::env::var_os("CODYNC_TEST_BUBBLEWRAP").is_some() || cfg!(target_os = "macos");
            assert!(!wanted, "the ports can't be limited here: {gap}");
            let (code, out) = run(4000, "print 'ran'");
            // The helper says why in every case, and the program never runs.
            assert_eq!(code, Some(126), "a tree that can't be held ran: {out}");
            assert!(!out.contains("ran"), "{out}");
            println!("checked the refusal only: {gap}");
            return;
        }
        let (listed, other) = (server("listed"), server("other"));

        let (_, out) = run(listed, &format!("{CONNECT} print get('127.0.0.1:{listed}')"));
        assert_eq!(out, "listed", "the listed port answers");
        let many = format!("{CONNECT} print get('127.0.0.1:{listed}') for 1..20");
        assert_eq!(run(listed, &many).1, "listed".repeat(20), "again and again");

        let (_, out) = run(listed, &format!("{CONNECT} print get('127.0.0.1:{other}')"));
        assert_eq!(out, "refused", "another local program could carry it out");
        // An address off this computer, past any proxy.
        let (_, out) = run(listed, &format!("{CONNECT} print get('1.1.1.1:443')"));
        assert_eq!(out, "refused", "a direct connection");

        // UDP: QUIC, or DNS to a server of its own. A port number listed for TCP isn't open to it either.
        let udp = UdpSocket::bind(("127.0.0.1", listed)).expect("the same number is free for UDP");
        udp.set_read_timeout(Some(Duration::from_millis(500))).expect("timeout");
        let send = format!(
            "use IO::Socket::INET; for my $to ('127.0.0.1:{listed}', '1.1.1.1:53') {{ \
             my $s = IO::Socket::INET->new(PeerAddr => $to, Proto => 'udp'); $s and $s->send('x') }} print 'done'"
        );
        let (_, out) = run(listed, &send);
        assert!(out.contains("done"), "{out}");
        assert!(udp.recv_from(&mut [0u8; 8]).is_err(), "a datagram got out");

        // A name lookup asks a server outside, so the name itself would carry data out.
        let (_, out) = run(listed, "print defined gethostbyname('example.com') ? 'resolved' : 'unknown'");
        assert_eq!(out, "unknown");

        // It may still listen for itself.
        let (_, out) = run(
            listed,
            "use IO::Socket::INET; print IO::Socket::INET->new(Listen => 1, LocalAddr => '127.0.0.1') ? 'listens' : $!",
        );
        assert_eq!(out, "listens");

        if backend() == Backend::Bubblewrap {
            // Nor does it see the sockets of the computer's other programs that have no path.
            let (_, out) = run(listed, "open(my $f, '<', '/proc/net/unix') or die; my @l = <$f>; print scalar(@l)");
            assert_eq!(out, "1", "only the header: {out}");
        }
        let (code, _) = run(listed, "exit 7");
        assert_eq!(code, Some(7), "its exit status comes through");
        println!("ports held by {}", backend().as_str());
    }
}
