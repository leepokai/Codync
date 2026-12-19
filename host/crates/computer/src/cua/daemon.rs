//! cua-driver on Windows and Linux: one daemon, started on first use and stopped with this process. It speaks its line
//! protocol on a socket in a private folder (Windows: a random named pipe): one JSON object per line,
//! `{method: "call", name, args, session_id, client_kind}` → `{ok, result | error}`.

use super::{CALL_TIMEOUT, Driver};
#[cfg(target_os = "linux")]
use crate::session::x_display;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Child;

pub struct Daemon {
    /// Holds `cua-driver.log`, and the socket's folder without a runtime dir.
    data_dir: PathBuf,
    /// What its socket's folder, or pipe, is called.
    name: &'static str,
    running: tokio::sync::Mutex<Option<(Child, String)>>,
}

impl Daemon {
    /// Starts nothing yet. Programs with different `name`s never share a driver.
    pub fn new(data_dir: PathBuf, name: &'static str) -> Self {
        Self { data_dir, name, running: tokio::sync::Mutex::default() }
    }

    async fn endpoint(&self) -> Result<String> {
        let mut daemon = self.running.lock().await;
        if let Some((child, endpoint)) = daemon.as_mut()
            && matches!(child.try_wait(), Ok(None))
        {
            return Ok(endpoint.clone());
        }
        let started = self.start().await?;
        let endpoint = started.1.clone();
        *daemon = Some(started);
        Ok(endpoint)
    }

    /// Spawns `cua-driver serve` and waits until it listens. It exits when the host does: its stdin
    /// closes then (`CUA_DRIVER_PARENT_LIVENESS_STDIN`), crash or not.
    async fn start(&self) -> Result<(Child, String)> {
        let exe =
            executable().context("The computer-use driver isn't installed next to codync-host. Reinstall Codync.")?;
        #[cfg(windows)]
        let endpoint = self.endpoint_name();
        #[cfg(target_os = "linux")]
        let endpoint = self.endpoint_name()?;
        let log = std::fs::File::create(self.data_dir.join("cua-driver.log"))?;
        let mut cmd = tokio::process::Command::new(&exe);
        cmd.args(["serve", "--socket", &endpoint])
            .env("CUA_DRIVER_EMBEDDED", "1")
            .env("CUA_DRIVER_PARENT_LIVENESS_STDIN", "1")
            .env("CUA_DRIVER_RS_TELEMETRY_ENABLED", "0")
            .env("CUA_DRIVER_RS_UPDATE_CHECK", "0")
            .stdin(std::process::Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .kill_on_drop(true);
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("SWAYSOCK").is_some() {
                cmd.env("CUA_DRIVER_RS_ENABLE_WAYLAND", "1");
            } else if let Some(display) = x_display() {
                cmd.env("DISPLAY", display);
            }
        }
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().with_context(|| format!("can't start {}", exe.display()))?;
        for _ in 0..100 {
            if let Some(status) = child.try_wait()? {
                bail!("the computer-use driver exited ({status}); see cua-driver.log in Codync's data folder");
            }
            if request(&endpoint, json!({"method": "list", "client_kind": "cli"})).await.is_ok() {
                tracing::info!(endpoint, "computer-use driver started");
                return Ok((child, endpoint));
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        bail!("the computer-use driver didn't start listening")
    }

    /// A socket in a directory only this user can open (whoever reaches it can drive the desktop),
    /// short enough for `sun_path`: under the login session's runtime dir, else the data dir,
    /// both private to this user already.
    #[cfg(target_os = "linux")]
    fn endpoint_name(&self) -> Result<String> {
        let parent = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| self.data_dir.clone(), PathBuf::from);
        private_socket(&parent.join(self.name))
    }

    /// A random pipe name: Windows lets another process add an instance to a name it can guess.
    #[cfg(windows)]
    fn endpoint_name(&self) -> String {
        format!(r"\\.\pipe\{}-{}", self.name, uuid::Uuid::new_v4())
    }
}

impl Driver for Daemon {
    async fn list(&self) -> Result<Vec<Value>> {
        let list = request(&self.endpoint().await?, json!({"method": "list", "client_kind": "cli"})).await?;
        let tools = list["tools"].as_array().context("the driver listed no tools")?;
        Ok(tools.iter().map(mcp_tool).collect())
    }

    async fn call(&self, session: &str, name: &str, args: Value) -> Result<Value> {
        let body = json!({"method": "call", "name": name, "args": args, "session_id": session, "client_kind": "cli"});
        request(&self.endpoint().await?, body).await
    }
}

/// `cua.sock` in `dir`, which only this user can open.
#[cfg(target_os = "linux")]
fn private_socket(dir: &std::path::Path) -> Result<String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let socket = dir.join("cua.sock");
    let _ = std::fs::remove_file(&socket);
    Ok(socket.to_string_lossy().into_owned())
}

/// The driver installed beside this program (`packaging/cua-driver/fetch.mjs`).
pub fn executable() -> Option<PathBuf> {
    let name = if cfg!(windows) { "cua-driver.exe" } else { "cua-driver" };
    std::env::current_exe().ok()?.parent().map(|dir| dir.join(name)).filter(|p| p.is_file())
}

/// One request on the daemon's line protocol.
async fn request(endpoint: &str, body: Value) -> Result<Value> {
    let exchange = async {
        #[cfg(unix)]
        let stream = tokio::net::UnixStream::connect(endpoint).await?;
        #[cfg(windows)]
        let stream = tokio::net::windows::named_pipe::ClientOptions::new().open(endpoint)?;
        exchange(stream, &body).await
    };
    let reply = tokio::time::timeout(CALL_TIMEOUT, exchange)
        .await
        .map_err(|_| anyhow!("the computer-use driver didn't answer in time"))?
        .context("can't reach the computer-use driver")?;
    if reply["ok"] == true {
        Ok(reply["result"].clone())
    } else {
        bail!("{}", reply["error"].as_str().unwrap_or("the computer-use driver refused the request"))
    }
}

async fn exchange(stream: impl AsyncRead + AsyncWrite + Unpin, body: &Value) -> Result<Value> {
    let mut stream = BufReader::new(stream);
    let mut line = serde_json::to_vec(body)?;
    line.push(b'\n');
    stream.get_mut().write_all(&line).await?;
    let mut reply = String::new();
    stream.read_line(&mut reply).await?;
    serde_json::from_str(&reply).context("the computer-use driver sent no JSON")
}

/// A tool as MCP lists it, from the daemon's own listing.
fn mcp_tool(t: &Value) -> Value {
    json!({
        "name": t["name"],
        "description": t["description"],
        "inputSchema": t["input_schema"],
        "annotations": {
            "readOnlyHint": t["read_only"],
            "destructiveHint": t["destructive"],
            "idempotentHint": t["idempotent"],
            "openWorldHint": t["open_world"],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn only_this_user_can_open_the_drivers_socket_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("codync-cua-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let socket = private_socket(&dir).unwrap();
        assert!(socket.ends_with("/cua.sock"));
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_drivers_pipe_cant_be_guessed() {
        let daemon = Daemon::new(PathBuf::new(), "codync-cua");
        assert_ne!(daemon.endpoint_name(), daemon.endpoint_name());
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn line_protocol_roundtrip() {
        let (a, b) = tokio::net::UnixStream::pair().unwrap();
        tokio::spawn(async move {
            let mut b = BufReader::new(b);
            let mut line = String::new();
            b.read_line(&mut line).await.unwrap();
            let req: Value = serde_json::from_str(&line).unwrap();
            let reply = json!({"ok": true, "result": {"echo": req["name"]}});
            b.get_mut().write_all(format!("{reply}\n").as_bytes()).await.unwrap();
        });
        let reply = exchange(a, &json!({"method": "call", "name": "list_windows"})).await.unwrap();
        assert_eq!(reply["result"]["echo"], "list_windows");
    }
}
