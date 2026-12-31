//! What the system's own table says runs on this computer, on Unix: each process, what started it and what it was
//! started with. Read from the system itself, never through `ps`: on a busy Mac `ps -A` can take half a minute to
//! answer, while the table answers at once, and a thread's turn waits for it.

use super::process::{JobProcess, descendants};
use anyhow::{Context, Result};
use std::time::Duration;

/// How long the programs of a [`tree`] get to tell what they were started with. That is kept in each one's own memory,
/// not in the table, so one whose memory can't be read now holds up the read.
const ARGUMENTS_WAIT: Duration = Duration::from_secs(2);

/// Every process on this computer that still runs, by the kernel's name for it (its file's, cut to 15 characters).
pub async fn list_processes() -> Result<Vec<JobProcess>> {
    tokio::task::spawn_blocking(listed).await?
}

/// [`list_processes`], on a thread that may block.
pub(super) fn listed() -> Result<Vec<JobProcess>> {
    whole(pids()?.into_iter().filter_map(row).collect())
}

/// `listed`, unless this very process isn't in it: a table that didn't read would pass for a computer where nothing
/// runs, and an agent's work for work that ended.
fn whole(listed: Vec<JobProcess>) -> Result<Vec<JobProcess>> {
    let own = std::process::id();
    anyhow::ensure!(listed.iter().any(|process| process.pid == own), "the system's table of processes didn't read");
    Ok(listed)
}

/// `leader` in `listed` with everything under it, and what each was started with ([`JobProcess::args`]). On macOS each
/// goes by the name it was started under, or gave itself since, as `ps` shows it: the kernel has its file's, which for
/// Claude Code is a version number. When that can't be read in time, the tree is as `listed` has it.
pub async fn tree(listed: &[JobProcess], leader: u32) -> Vec<JobProcess> {
    let itself = listed.iter().filter(|process| process.pid == leader).cloned();
    told(itself.chain(descendants(listed, leader)).collect(), arguments, ARGUMENTS_WAIT).await
}

/// `tree` with what `arguments` reads of each process, if it is through within `wait`.
async fn told(
    mut tree: Vec<JobProcess>,
    arguments: impl Fn(u32) -> Option<Vec<String>> + Send + 'static,
    wait: Duration,
) -> Vec<JobProcess> {
    let pids: Vec<u32> = tree.iter().map(|process| process.pid).collect();
    let read = tokio::task::spawn_blocking(move || pids.into_iter().map(arguments).collect::<Vec<_>>());
    let Ok(Ok(read)) = tokio::time::timeout(wait, read).await else {
        tracing::warn!(processes = tree.len(), "couldn't read in time what an agent's programs were started with");
        return tree;
    };
    for (process, args) in tree.iter_mut().zip(read) {
        process.args = args.unwrap_or_default();
        if cfg!(target_os = "macos")
            && let Some(name) = process.args.first().filter(|name| !name.is_empty())
        {
            process.name.clone_from(name);
        }
    }
    tree
}

/// The pid of every process.
#[cfg(target_os = "macos")]
fn pids() -> Result<Vec<u32>> {
    let mut pids: Vec<libc::pid_t> = vec![0; 4096];
    loop {
        let size = libc::c_int::try_from(size_of_val(pids.as_slice()))?;
        // SAFETY: proc_listallpids writes at most `size` bytes, into this buffer.
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
        let count = usize::try_from(count).map_err(|_| std::io::Error::last_os_error()).context("listing processes")?;
        // A full buffer may have left some out.
        if count < pids.len() {
            pids.truncate(count);
            return Ok(pids.into_iter().filter_map(|pid| u32::try_from(pid).ok()).collect());
        }
        pids.resize(pids.len() * 2, 0);
    }
}

/// The pid of every process.
#[cfg(target_os = "linux")]
fn pids() -> Result<Vec<u32>> {
    let entries = std::fs::read_dir("/proc").context("listing processes")?;
    Ok(entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect())
}

/// `pid`'s row in the table; `None` once it ended, a zombie included.
#[cfg(target_os = "macos")]
fn row(pid: u32) -> Option<JobProcess> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdshortinfo>()).ok()?;
    // SAFETY: zero is a valid proc_bsdshortinfo value; proc_pidinfo writes at most `size` bytes, into this object.
    let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
    // SAFETY: as above; the 0 asks for no zombie.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, (&raw mut info).cast(), size) };
    let name: Vec<u8> = info.pbsi_comm.iter().map(|byte| byte.cast_unsigned()).take_while(|byte| *byte != 0).collect();
    let name = String::from_utf8_lossy(&name).into_owned();
    (read == size).then(|| JobProcess { pid: info.pbsi_pid, parent: info.pbsi_ppid, name, ..JobProcess::default() })
}

/// `pid`'s row in the table; `None` once it ended, a zombie included.
#[cfg(target_os = "linux")]
fn row(pid: u32) -> Option<JobProcess> {
    let Stat { name, parent, .. } = Stat::of(pid)?;
    Some(JobProcess { pid, parent, name, ..JobProcess::default() })
}

/// What `/proc/<pid>/stat` says of a process that still runs.
#[cfg(any(target_os = "linux", test))]
pub(super) struct Stat {
    name: String,
    parent: u32,
    /// When it started, in clock ticks since the computer did.
    pub(super) start: String,
}

#[cfg(any(target_os = "linux", test))]
impl Stat {
    /// `None` once the process ended, a zombie included.
    #[cfg(target_os = "linux")]
    pub(super) fn of(pid: u32) -> Option<Self> {
        // A name needn't be UTF-8.
        Self::parse(&String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/stat")).ok()?))
    }

    fn parse(row: &str) -> Option<Self> {
        // The name, in parentheses, may hold spaces and parentheses; its state, its parent and, 17 fields on, its start
        // follow.
        let (name, fields) = row.split_once('(')?.1.rsplit_once(')')?;
        let mut fields = fields.split_whitespace();
        let ended = matches!(fields.next()?, "Z" | "X");
        let parent = fields.next()?.parse().ok()?;
        let start = fields.nth(17)?.to_owned();
        (!ended).then(|| Self { name: name.to_owned(), parent, start })
    }
}

/// What `pid` was started with, its own name first; `None` when that can't be read (it ended, or is another user's).
#[cfg(target_os = "macos")]
fn arguments(pid: u32) -> Option<Vec<String>> {
    /// The most a program's arguments and variables can take (`kern.argmax`). A smaller buffer gets their end, not
    /// their beginning.
    const MOST: usize = 1024 * 1024;
    let mut buffer = vec![0_u8; MOST];
    let mut size = buffer.len();
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, libc::pid_t::try_from(pid).ok()?];
    // SAFETY: the name holds the 3 numbers told; sysctl writes at most `size` bytes, into this buffer, and how many to
    // `size`.
    let read = unsafe {
        libc::sysctl(name.as_mut_ptr(), 3, buffer.as_mut_ptr().cast(), &raw mut size, std::ptr::null_mut(), 0)
    };
    (read == 0).then(|| parse_arguments(buffer.get(..size)?)).flatten()
}

/// How many arguments there are, the program's file, zeros, and each argument with a zero after it; then its variables,
/// which are left out.
#[cfg(any(target_os = "macos", test))]
fn parse_arguments(read: &[u8]) -> Option<Vec<String>> {
    let (count, read) = read.split_first_chunk()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let read = &read[read.iter().position(|byte| *byte == 0)?..];
    let read = &read[read.iter().position(|byte| *byte != 0)?..];
    Some(read.split(|byte| *byte == 0).take(count).map(|arg| String::from_utf8_lossy(arg).into_owned()).collect())
}

/// What `pid` was started with, its own name first; `None` when that can't be read (it ended, or is the kernel's own).
#[cfg(target_os = "linux")]
fn arguments(pid: u32) -> Option<Vec<String>> {
    let read = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let read = read.strip_suffix(&[0])?;
    Some(read.split(|byte| *byte == 0).map(|arg| String::from_utf8_lossy(arg).into_owned()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::program_name;
    use std::io::Read as _;
    use std::os::unix::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};

    /// A program started as `name`, once it runs.
    fn started_as(name: &str) -> Child {
        let mut command = Command::new("perl");
        command.arg0(name).args(["-e", "$| = 1; print 'x'; sleep 60", "mcp"]);
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().expect("perl runs");
        child.stdout.as_mut().expect("piped").read_exact(&mut [0]).expect("it runs");
        child
    }

    #[tokio::test]
    async fn what_runs_is_listed_under_what_started_it_until_it_ends() {
        let mut child = started_as("perl");
        let me = std::process::id();
        let listed = list_processes().await.expect("the table reads");
        let parent = |pid| listed.iter().find(|process| process.pid == pid).map(|process| process.parent);
        assert_eq!(parent(me), Some(std::os::unix::process::parent_id()));
        assert_eq!(parent(child.id()), Some(me));
        let own = listed.iter().find(|process| process.pid == child.id()).expect("listed");
        assert!(program_name(&own.name).starts_with("perl"), "{}", own.name);

        child.kill().expect("it still ran");
        let pid = child.id();
        // SAFETY: zero is a valid siginfo value; waitid writes only into this object.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: as above; this waits for the child's end and leaves it a zombie.
        let ended = unsafe { libc::waitid(libc::P_PID, pid, &raw mut info, libc::WEXITED | libc::WNOWAIT) };
        assert_eq!(ended, 0);
        let listed = list_processes().await.expect("the table reads");
        assert!(listed.iter().all(|process| process.pid != pid), "a zombie runs nothing");
        child.wait().expect("reaped");
    }

    #[tokio::test]
    async fn a_tree_tells_what_each_program_was_started_with() {
        let mut child = started_as("/a folder/claude");
        let listed = list_processes().await.expect("the table reads");
        let tree = tree(&listed, child.id()).await;
        child.kill().and_then(|()| child.wait()).expect("it still ran");
        let [program] = tree.as_slice() else { panic!("the program alone: {tree:?}") };
        assert_eq!(program.args, ["/a folder/claude", "-e", "$| = 1; print 'x'; sleep 60", "mcp"]);
        // Linux' kernel takes the name a program gives itself; macOS' never does.
        let name = if cfg!(target_os = "macos") { "claude" } else { "perl" };
        assert_eq!(program_name(&program.name), name);
    }

    #[tokio::test]
    async fn arguments_that_dont_come_in_time_hold_nothing_up() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let late = move |_| {
            let _ = held.recv();
            Some(vec!["claude".to_owned()])
        };
        let listed = vec![JobProcess { pid: 7, name: "2.1.34".to_owned(), ..JobProcess::default() }];
        let tree = told(listed, late, Duration::ZERO).await;
        drop(release);
        assert_eq!(tree[0].name, "2.1.34", "the kernel's name stays");
        assert_eq!(tree[0].args, [] as [String; 0]);
    }

    #[test]
    fn a_table_without_this_process_didnt_read() {
        let own = JobProcess { pid: std::process::id(), ..JobProcess::default() };
        assert!(whole(vec![own]).is_ok());
        assert!(whole(Vec::new()).is_err(), "an empty one would say that nothing runs");
    }

    #[test]
    fn a_name_may_hold_spaces_and_parentheses() {
        let fields = "10 10 10 0 -1 4194304 1 0 0 0 0 0 0 0 20 0 1 0 98765 0 0";
        let stat = Stat::parse(&format!("12 (a) (b c) S {fields}\n")).expect("a whole row");
        assert_eq!((stat.name.as_str(), stat.parent, stat.start.as_str()), ("a) (b c", 10, "98765"));
        assert!(Stat::parse(&format!("12 (sh) Z {fields}\n")).is_none(), "a zombie");
        assert!(Stat::parse("12 (sh) S 10").is_none(), "a row cut short");
    }

    #[test]
    fn arguments_are_told_from_the_programs_file_and_its_variables() {
        let count = 2_i32.to_ne_bytes();
        let read = [&count[..], b"/usr/bin/tool\0\0\0\0tool\0mcp\0KEY=value\0"].concat();
        assert_eq!(parse_arguments(&read), Some(vec!["tool".to_owned(), "mcp".to_owned()]));
        assert_eq!(parse_arguments(&count), None);
    }
}
