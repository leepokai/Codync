//! `codync-host sandbox-run <policy JSON> -- <program> <args…>`: applies the policy to this process and becomes the
//! program. The host puts it in front of a sandboxed agent's command line (`sandbox::wrap_command`).
//!
//! On Windows the host passes `sandbox-run --env` instead, with the policy and the agent's command line in
//! [`POLICY_ENV`] and [`COMMAND_ENV`]: `cmd` has no way to quote JSON's quotes, and a policy can be longer than a `cmd`
//! line may be (8191 characters). The helper stays the container's parent there (`codync_sandbox::exec`).

use std::ffi::OsString;

/// The helper's first argument.
pub(crate) const RUN_ARG: &str = "sandbox-run";

/// Windows: the argument that says the policy and the command are in the environment.
#[cfg(windows)]
pub(crate) const FROM_ENV: &str = "--env";
/// Windows: the variable holding the policy's JSON.
#[cfg(windows)]
pub(crate) const POLICY_ENV: &str = "CODYNC_SANDBOX_POLICY";
/// Windows: the variable holding the agent's command line (run by `cmd`, `codync_agent::shell::line`).
#[cfg(windows)]
pub(crate) const COMMAND_ENV: &str = "CODYNC_SANDBOX_COMMAND";

/// `<policy> -- <program> <args…>`, or on Windows `--env`.
pub(crate) fn run_args(args: &[OsString]) -> ! {
    match args {
        [policy, dashes, argv @ ..] if dashes == "--" && !argv.is_empty() => {
            run(&policy.to_string_lossy(), argv, Vec::new())
        }
        #[cfg(windows)]
        [flag] if flag == FROM_ENV => from_env(),
        _ => {
            eprintln!("usage: codync-host {RUN_ARG} <policy JSON> -- <program> [args…]");
            std::process::exit(2)
        }
    }
}

/// Windows: takes the policy and the command line out of the environment, sets what the command line's `cmd` reads
/// (its leading `KEY=value` assignments and the line itself), and runs it. Runs before any other thread exists
/// (`main`), so changing the environment is sound.
#[cfg(windows)]
fn from_env() -> ! {
    let take = |name: &str| {
        let value = std::env::var(name).ok();
        // SAFETY: single-threaded: `main` calls this before any runtime or thread starts.
        unsafe { std::env::remove_var(name) };
        value
    };
    let (Some(policy), Some(command)) = (take(POLICY_ENV), take(COMMAND_ENV)) else {
        eprintln!("codync sandbox: {POLICY_ENV} and {COMMAND_ENV} must be set");
        std::process::exit(126)
    };
    let shell = codync_agent::shell::line(&command);
    for (name, value) in &shell.env {
        // SAFETY: single-threaded, as above.
        unsafe {
            if value.is_empty() {
                std::env::remove_var(name);
            } else {
                std::env::set_var(name, value);
            }
        }
    }
    // The command's own variables are Codync's, set after the filter on Unix (`sh` sets them): kept here too.
    let keep = shell.env.iter().map(|(name, _)| name.clone()).collect();
    let argv: Vec<OsString> = std::iter::once(shell.program.to_owned()).chain(shell.args).map(OsString::from).collect();
    run(&policy, &argv, keep)
}

/// Never returns when the program starts; on any failure prints why and exits 126 (the shell's "can't run").
/// `keep`: variables passed on even when they look like secrets.
fn run(policy: &str, argv: &[OsString], keep: Vec<String>) -> ! {
    let error = match serde_json::from_str::<codync_sandbox::Policy>(policy) {
        Ok(mut policy) => {
            policy.env = std::mem::take(&mut policy.env).keeping(keep);
            codync_sandbox::exec(&policy, argv).to_string()
        }
        Err(e) => format!("the sandbox policy isn't valid: {e}"),
    };
    eprintln!("codync sandbox: {error}");
    std::process::exit(126)
}
