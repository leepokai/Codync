//! One Chrome: started on a pipe only this process holds, asked through its [`Switchboard`], and closed so its
//! sign-ins are kept.

use crate::downloads::Downloads;
use crate::install::{Failure, fail};
use crate::switchboard::{Pipe, Switchboard};
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

const START: Duration = Duration::from_secs(30);
const CLOSE: Duration = Duration::from_secs(5);
/// How much of what Chrome says while it starts is kept, to tell why it didn't.
const SAID: u64 = 16 * 1024;
/// Sign-ins that last until the browser closes, which would be after a few idle minutes here: kept beside the profile's
/// own cookies.
const SESSION_COOKIES: &str = "codync-session-cookies.json";

const ARGS: [&str; 13] = [
    "--headless=new",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-sync",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-extensions",
    "--disable-component-extensions-with-background-pages",
    // Its own key store, so it never asks for the user's keychain.
    "--password-store=basic",
    "--use-mock-keychain",
    "--hide-scrollbars",
    "--window-size=1280,800",
    "about:blank",
];

pub struct Chrome {
    child: Child,
    board: Arc<Switchboard>,
    downloads: Arc<Downloads>,
    profile: PathBuf,
}

impl Chrome {
    /// Starts `program` on the profile at `profile`, which no other Chrome may have open. What it downloads goes to the
    /// folder `downloads`.
    pub async fn start(program: &Path, profile: &Path, downloads: &Path) -> Result<Self> {
        private_folder(profile).await?;
        let (mut child, pipe) = spawn(program, profile).map_err(|e| fail(Failure::WontStart, e))?;
        let mut stderr = child.stderr.take().context("no stderr")?;
        let said = tokio::spawn(async move {
            let mut said = Vec::new();
            let _ = (&mut stderr).take(SAID).read_to_end(&mut said).await;
            // Read on, so Chrome never waits for a full pipe; what it says later may name pages.
            tokio::spawn(async move { tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await });
            String::from_utf8_lossy(&said).into_owned()
        });
        let board = Switchboard::start(pipe).await?;
        let answered = tokio::time::timeout(START, board.call(None, "Browser.getVersion", json!({}))).await;
        if !matches!(answered, Ok(Ok(_))) {
            let _ = child.kill().await;
            let said = tokio::time::timeout(Duration::from_secs(1), said).await;
            let said = said.ok().and_then(Result::ok).unwrap_or_default();
            return Err(fail(why(&said), anyhow!("Chrome didn't answer")));
        }
        let downloads = Downloads::follow(&board, downloads).await?;
        board.follow_tabs().await?;
        let chrome = Self { child, board, downloads, profile: profile.to_owned() };
        if let Err(e) = chrome.restore_session_cookies().await {
            tracing::warn!("browser: couldn't bring back session cookies: {e:#}");
        }
        Ok(chrome)
    }

    pub fn board(&self) -> &Arc<Switchboard> {
        &self.board
    }

    pub fn downloads(&self) -> &Arc<Downloads> {
        &self.downloads
    }

    /// Whether it still runs.
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Closes it as its own menu would, so the profile is whole; one that doesn't close in time is ended.
    pub async fn close(mut self) {
        if self.running() {
            let saved = tokio::time::timeout(CLOSE, self.save_session_cookies()).await;
            if !matches!(saved, Ok(Ok(()))) {
                tracing::warn!("browser: couldn't keep session cookies");
            }
            let _ = tokio::time::timeout(CLOSE, self.board.call(None, "Browser.close", json!({}))).await;
        }
        if tokio::time::timeout(CLOSE, self.child.wait()).await.is_err() {
            let _ = self.child.kill().await;
        }
    }

    async fn save_session_cookies(&self) -> Result<()> {
        let all = self.board.call(None, "Storage.getCookies", json!({})).await?;
        let kept: Vec<Value> = all["cookies"].as_array().into_iter().flatten().filter_map(session_cookie).collect();
        let file = self.profile.join(SESSION_COOKIES);
        write_private(&file, &serde_json::to_vec(&kept)?).await
    }

    async fn restore_session_cookies(&self) -> Result<()> {
        let file = self.profile.join(SESSION_COOKIES);
        let kept = match tokio::fs::read(&file).await {
            Ok(kept) => kept,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        // Written again when it closes; a sign-out meanwhile must not come back from it.
        tokio::fs::remove_file(&file).await?;
        let kept: Vec<Value> = serde_json::from_slice(&kept)?;
        if !kept.is_empty() {
            self.board.call(None, "Storage.setCookies", json!({"cookies": kept})).await?;
        }
        Ok(())
    }
}

/// A cookie of `Storage.getCookies` that ends with the browser, as `Storage.setCookies` takes it.
fn session_cookie(cookie: &Value) -> Option<Value> {
    const KEPT: [&str; 11] = [
        "name",
        "value",
        "domain",
        "path",
        "secure",
        "httpOnly",
        "sameSite",
        "priority",
        "sourceScheme",
        "sourcePort",
        "partitionKey",
    ];
    if cookie["session"] != true {
        return None;
    }
    let fields = cookie.as_object()?.iter().filter(|(name, _)| KEPT.contains(&name.as_str()));
    Some(Value::Object(fields.map(|(name, value)| (name.clone(), value.clone())).collect()))
}

/// Why Chrome didn't start, from what it said.
fn why(said: &str) -> Failure {
    if said.contains("error while loading shared libraries") {
        Failure::MissingLibraries
    } else if said.contains("No usable sandbox") || said.contains("without --no-sandbox") {
        Failure::NoSandbox
    } else {
        Failure::WontStart
    }
}

/// `folder`, made if it's missing, for this user only.
pub(crate) async fn private_folder(folder: &Path) -> Result<()> {
    tokio::fs::create_dir_all(folder).await.with_context(|| format!("creating {}", folder.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).await?;
    }
    Ok(())
}

/// Writes `content` to `file`, which only this user can read from its first byte.
pub(crate) async fn write_private(file: &Path, content: &[u8]) -> Result<()> {
    match tokio::fs::remove_file(file).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut open = options.open(file).await?;
    open.write_all(content).await?;
    open.flush().await?;
    Ok(())
}

fn command(program: &Path, profile: &Path) -> Command {
    let mut command = Command::new(program);
    command.arg(format!("--user-data-dir={}", profile.display()));
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    command
}

/// Chrome reads its pipe from descriptor 3 and answers on 4.
#[cfg(unix)]
fn spawn(program: &Path, profile: &Path) -> std::io::Result<(Child, Pipe)> {
    use std::os::fd::AsRawFd;
    let (from_us, to_chrome) = std::io::pipe()?;
    let (from_chrome, to_us) = std::io::pipe()?;
    let (reads, writes) = (from_us.as_raw_fd(), to_us.as_raw_fd());
    let mut command = command(program, profile);
    // A group of its own: Ctrl-C in the host's terminal closes it through the host.
    command.arg("--remote-debugging-pipe").args(ARGS).process_group(0);
    // SAFETY: between fork and exec only fcntl and dup2 run, both async-signal-safe, on descriptors that stay open
    // until `spawn` returns.
    unsafe {
        command.pre_exec(move || {
            // Moved out of the way first: either may be 3 or 4 itself.
            let reads = moved(reads)?;
            let writes = moved(writes)?;
            for (from, to) in [(reads, 3), (writes, 4)] {
                if libc::dup2(from, to) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    Ok((child, Pipe { reads: from_chrome, writes: to_chrome }))
}

/// A copy of `fd` numbered 10 or more, closed by exec.
#[cfg(unix)]
fn moved(fd: i32) -> std::io::Result<i32> {
    // SAFETY: fcntl on a descriptor this process has open; no memory is passed.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) };
    if copy == -1 { Err(std::io::Error::last_os_error()) } else { Ok(copy) }
}

/// Chrome gets its two ends as handles it inherits, named on its command line.
#[cfg(windows)]
fn spawn(program: &Path, profile: &Path) -> std::io::Result<(Child, Pipe)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (from_us, to_chrome) = std::io::pipe()?;
    let (from_chrome, to_us) = std::io::pipe()?;
    let (reads, writes) = (from_us.as_raw_handle(), to_us.as_raw_handle());
    for handle in [reads, writes] {
        // SAFETY: both handles are open here and until `spawn` returns.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    let mut command = command(program, profile);
    command.arg("--remote-debugging-pipe");
    command.arg(format!("--remote-debugging-io-pipes={},{}", reads as usize, writes as usize));
    let child = command.args(ARGS).creation_flags(CREATE_NO_WINDOW).spawn()?;
    Ok((child, Pipe { reads: from_chrome, writes: to_chrome }))
}

#[cfg(test)]
mod tests;
