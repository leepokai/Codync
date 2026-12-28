//! The running node's local door: `codync-network <command>` from any terminal or agent on this
//! computer sends its words over a socket only this user can open, and prints the answer.

#[cfg(not(unix))]
pub use other::{ask, serve};
#[cfg(unix)]
pub use unix::{ask, serve};

#[cfg(unix)]
mod unix {
    use super::super::Daemon;
    use anyhow::{Context, Result, bail};
    use serde_json::{Value, json};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::path::Path;
    use std::sync::Arc;
    use tokio::net::UnixStream;

    const SOCKET: &str = "control.sock";
    /// What a socket path may hold, with room to spare (`sun_path` is 104 bytes on macOS).
    const MAX_SOCKET_PATH: usize = 100;

    /// In the state folder, or, when that path is too long for a socket, in a folder of its own in the temporary
    /// folder. That one may be everyone's, so both sides check who the other is ([`same_user`]).
    fn socket_path(dir: &Path) -> std::path::PathBuf {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let path = dir.join(SOCKET);
        if path.as_os_str().len() <= MAX_SOCKET_PATH {
            return path;
        }
        let mut hasher = DefaultHasher::new();
        dir.hash(&mut hasher);
        std::env::temp_dir().join(format!("codync-network-{:016x}", hasher.finish())).join(SOCKET)
    }

    /// Whether the other end of `conn` runs as `user`, or as root, which reaches this user's files anyway.
    fn same_user(conn: &UnixStream, user: u32) -> bool {
        conn.peer_cred().is_ok_and(|peer| [user, 0].contains(&peer.uid()))
    }

    /// The user whose state folder `dir` is.
    fn owner(dir: &Path) -> Result<u32> {
        Ok(std::fs::metadata(dir).context("codync-network has no state folder here yet")?.uid())
    }

    /// Makes `folder` for `user` alone; one that is there already must be so too.
    fn make_own_folder(folder: &Path, user: u32) -> Result<()> {
        let made = std::fs::DirBuilder::new().mode(0o700).recursive(true).create(folder);
        made.context("couldn't make the control socket's folder")?;
        let at = std::fs::symlink_metadata(folder)?;
        if !at.is_dir() || at.uid() != user || at.mode() & 0o077 != 0 {
            bail!("{} isn't this user's own folder", folder.display());
        }
        Ok(())
    }

    pub fn serve(dir: &Path, daemon: Arc<Daemon>) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let path = socket_path(dir);
        let user = owner(dir)?;
        if let Some(folder) = path.parent().filter(|folder| *folder != dir) {
            make_own_folder(folder, user)?;
        }
        // A socket left by a node that stopped.
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).context("couldn't open the control socket")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        tokio::spawn(async move {
            while let Ok((conn, _)) = listener.accept().await {
                if !same_user(&conn, user) {
                    continue;
                }
                let daemon = daemon.clone();
                tokio::spawn(async move {
                    let (read, mut write) = conn.into_split();
                    let Ok(Some(line)) = BufReader::new(read).lines().next_line().await else { return };
                    let answer = match serde_json::from_str::<Vec<String>>(&line) {
                        Ok(words) => match daemon.command(&words).await {
                            Ok(out) => json!({"ok": out}),
                            Err(e) => json!({"error": format!("{e:#}")}),
                        },
                        Err(_) => json!({"error": "unreadable request"}),
                    };
                    let _ = write.write_all(format!("{answer}\n").as_bytes()).await;
                });
            }
        });
        Ok(())
    }

    pub async fn ask(dir: &Path, words: &[String]) -> Result<String> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        const OFF: &str = "codync-network isn't running on this computer; start it with `codync-network up`";
        let conn = UnixStream::connect(socket_path(dir)).await.context(OFF)?;
        if !same_user(&conn, owner(dir)?) {
            bail!("another user's program answers there: {OFF}");
        }
        let (read, mut write) = conn.into_split();
        write.write_all(format!("{}\n", serde_json::to_string(words)?).as_bytes()).await?;
        let line = BufReader::new(read).lines().next_line().await?.unwrap_or_default();
        let answer: Value = serde_json::from_str(&line).context("the node gave an unreadable answer")?;
        match (answer["ok"].as_str(), answer["error"].as_str()) {
            (Some(out), _) => Ok(out.into()),
            (_, Some(error)) => bail!("{error}"),
            _ => bail!("the node gave an unreadable answer"),
        }
    }
}

// ponytail: Windows gets the control door (a named pipe) with Windows support; until then its node
// takes commands typed where it runs.
#[cfg(not(unix))]
mod other {
    use super::super::Daemon;
    use anyhow::{Result, bail};
    use std::path::Path;
    use std::sync::Arc;

    #[expect(clippy::unnecessary_wraps, reason = "Windows stub: keeps the Unix version's signature")]
    pub fn serve(_dir: &Path, _daemon: Arc<Daemon>) -> Result<()> {
        Ok(())
    }

    pub async fn ask(_dir: &Path, _words: &[String]) -> Result<String> {
        bail!("on Windows, type commands where codync-network runs")
    }
}
