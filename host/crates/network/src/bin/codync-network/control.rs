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
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use tokio::net::UnixStream;

    const SOCKET: &str = "control.sock";
    /// What a socket path may hold, with room to spare (`sun_path` is 104 bytes on macOS).
    const MAX_SOCKET_PATH: usize = 100;

    /// In the state folder, or, when that path is too long for a socket, in a folder of its own in the temporary
    /// folder. That one may be everyone's, so both sides check who the other is ([`runs_as`]).
    fn socket_path(dir: &Path) -> PathBuf {
        socket_path_in(dir, &std::env::temp_dir())
    }

    /// [`socket_path`] with `temp` as the temporary folder; `/tmp` when that one's path is too long as well.
    fn socket_path_in(dir: &Path, temp: &Path) -> PathBuf {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let fits = |path: &PathBuf| path.as_os_str().len() <= MAX_SOCKET_PATH;
        let mut hasher = DefaultHasher::new();
        dir.hash(&mut hasher);
        let own = Path::new(&format!("codync-network-{:016x}", hasher.finish())).join(SOCKET);
        Some(dir.join(SOCKET))
            .filter(fits)
            .or_else(|| Some(temp.join(&own)).filter(fits))
            .unwrap_or_else(|| Path::new("/tmp").join(&own))
    }

    /// Whether the other end of `conn` runs as one of `users`, or as root, which reaches this user's files anyway.
    fn runs_as(conn: &UnixStream, users: &[u32]) -> bool {
        conn.peer_cred().is_ok_and(|peer| peer.uid() == 0 || users.contains(&peer.uid()))
    }

    /// The user this process runs as: what the other end of a socket sees.
    fn own_user() -> Result<u32> {
        let (end, _other) = UnixStream::pair()?;
        Ok(end.peer_cred()?.uid())
    }

    /// Whose program may answer for the node of `dir`: this user's, or the folder's owner's, which holds the
    /// node's key (root asking a user's node).
    fn answerers(dir: &Path) -> Result<[u32; 2]> {
        let folder = std::fs::metadata(dir).context("codync-network has no state folder here yet")?;
        Ok([own_user()?, folder.uid()])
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
        let user = own_user()?;
        if let Some(folder) = path.parent().filter(|folder| *folder != dir) {
            make_own_folder(folder, user)?;
        }
        // A socket left by a node that stopped.
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).context("couldn't open the control socket")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        tokio::spawn(async move {
            while let Ok((conn, _)) = listener.accept().await {
                if !runs_as(&conn, &[user]) {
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
        if !runs_as(&conn, &answerers(dir)?) {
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

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        /// A folder of this test's own, short enough for a socket, and the user it is made as.
        fn scratch(name: &str) -> (PathBuf, u32) {
            let dir = Path::new("/tmp").join(format!("cn-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a temp folder");
            let me = std::fs::metadata(&dir).expect("made").uid();
            (dir, me)
        }

        #[tokio::test]
        async fn only_a_named_user_or_root_passes_on_either_end() {
            let (dir, me) = scratch("peer");
            let listener = tokio::net::UnixListener::bind(dir.join(SOCKET)).expect("a socket");
            let conn = UnixStream::connect(dir.join(SOCKET)).await.expect("connected");
            let (accepted, _) = listener.accept().await.expect("accepted");
            assert!(runs_as(&conn, &[me]) && runs_as(&accepted, &[me]));
            // Root passes for anyone, so a test run as root can't tell the two apart.
            assert_eq!(runs_as(&conn, &[me + 1]), me == 0);
            assert_eq!(runs_as(&accepted, &[me + 1]), me == 0);
            let _ = std::fs::remove_dir_all(dir);
        }

        #[tokio::test]
        async fn a_state_folder_of_another_user_still_takes_this_users_node() {
            let (dir, me) = scratch("owner");
            assert_eq!(own_user().expect("known"), me);
            let _ = std::fs::remove_dir_all(dir);
            // `/` is root's, whoever runs this.
            assert_eq!(answerers(Path::new("/")).expect("there"), [me, 0]);
        }

        #[test]
        fn the_socket_path_fits_a_socket_however_long_the_folders_are() {
            let (short, long) = (Path::new("/state"), PathBuf::from("/").join("x".repeat(100)));
            assert_eq!(socket_path_in(short, &long), short.join(SOCKET));
            assert!(socket_path_in(&long, Path::new("/var/temp")).starts_with("/var/temp"));
            for temp in [70, 200].map(|length| PathBuf::from("/").join("t".repeat(length - 1))) {
                let path = socket_path_in(&long, &temp);
                assert!(path.starts_with("/tmp") && path.as_os_str().len() <= MAX_SOCKET_PATH, "{}", path.display());
            }
        }

        #[test]
        fn the_sockets_folder_is_made_private_and_one_others_can_open_is_refused() {
            let (dir, me) = scratch("folder");
            let fresh = dir.join("fresh");
            make_own_folder(&fresh, me).expect("made");
            assert_eq!(std::fs::metadata(&fresh).expect("there").mode() & 0o777, 0o700);
            make_own_folder(&fresh, me).expect("its own folder again, after a restart");

            let open = dir.join("open");
            std::fs::create_dir(&open).expect("made");
            std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).expect("opened to others");
            assert!(make_own_folder(&open, me).is_err(), "others can open it");
            let link = dir.join("link");
            std::os::unix::fs::symlink(&fresh, &link).expect("linked");
            assert!(make_own_folder(&link, me).is_err(), "a link, not a folder");
            assert!(make_own_folder(&fresh, me + 1).is_err(), "another user's");
            let _ = std::fs::remove_dir_all(dir);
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
