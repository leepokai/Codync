use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;

/// Starts the bridge against `port` with piped stdio.
fn bridge(port: u16) -> tokio::process::Child {
    Command::new(env!("CARGO_BIN_EXE_codync-host"))
        .args(["bridge", "--port", &port.to_string()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("start the bridge")
}

#[tokio::test]
async fn bridge_pipes_stdio_to_loopback_and_half_closes() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let echo = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (mut read, mut write) = socket.split();
        tokio::io::copy(&mut read, &mut write).await.unwrap();
    });
    let mut child = bridge(port);
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"ping").await.unwrap();
    drop(stdin);

    let mut stdout = child.stdout.take().unwrap();
    let mut output = Vec::new();
    stdout.read_to_end(&mut output).await.unwrap();
    assert_eq!(output, b"ping");
    let status = child.wait().await.unwrap();
    assert!(status.success(), "bridge failed: {status}");
    echo.await.unwrap();
}

#[tokio::test]
async fn bridge_exits_when_the_loopback_peer_closes_first() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut byte = [0];
        socket.read_exact(&mut byte).await.unwrap();
    });
    let mut child = bridge(port);
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"x").await.unwrap();
    server.await.unwrap();
    if tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await.is_err() {
        child.kill().await.unwrap();
        panic!("bridge stayed behind after the loopback peer closed");
    }
    drop(stdin);
}

#[tokio::test]
async fn bridge_carries_an_authenticated_api_request() {
    let home = std::env::temp_dir().join(format!("codync-bridge-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    let (mut host, base) = common::serve(&home).await;
    let port = base.rsplit_once(':').unwrap().1.parse::<u16>().unwrap();
    let token = std::fs::read_to_string(home.join("token")).unwrap();
    let mut child = bridge(port);
    let mut stdin = child.stdin.take().unwrap();
    let request = format!(
        "POST /api/screenStatus HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
        token.trim()
    );
    stdin.write_all(request.as_bytes()).await.unwrap();

    // HTTP clients don't half-close while they wait for the response. The host's `Connection: close`
    // answer ends the output side, which is the bridge process's cue to exit.
    let mut stdout = child.stdout.take().unwrap();
    let mut output = Vec::new();
    stdout.read_to_end(&mut output).await.unwrap();
    let response = String::from_utf8_lossy(&output);
    let mut stderr = child.stderr.take().unwrap();
    let mut errors = Vec::new();
    stderr.read_to_end(&mut errors).await.unwrap();
    let status = child.wait().await.unwrap();
    let errors = String::from_utf8_lossy(&errors);
    assert!(status.success(), "bridge failed: {status}; stderr: {errors}");
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "unexpected API response through bridge: {response}; stderr: {errors}"
    );
    assert!(response.contains("\r\n\r\n"), "the API response has a body separator: {response}");
    common::stop(&mut host);
    let _ = std::fs::remove_dir_all(&home);
}
