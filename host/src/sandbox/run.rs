//! `codync-host sandbox-run <policy JSON> -- <program> <args…>`: applies the policy to this process and becomes the
//! program. The host puts it in front of a sandboxed agent's command line (`sandbox::wrap_command`).

use std::ffi::OsString;

/// The helper's first argument.
pub(crate) const RUN_ARG: &str = "sandbox-run";

/// `<policy> -- <program> <args…>`.
pub(crate) fn run_args(args: &[OsString]) -> ! {
    match args {
        [policy, dashes, argv @ ..] if dashes == "--" && !argv.is_empty() => run(&policy.to_string_lossy(), argv),
        _ => {
            eprintln!("usage: codync-host {RUN_ARG} <policy JSON> -- <program> [args…]");
            std::process::exit(2)
        }
    }
}

/// Never returns when the program starts; on any failure prints why and exits 126 (the shell's "can't run").
pub(crate) fn run(policy: &str, argv: &[OsString]) -> ! {
    let error = match serde_json::from_str::<codync_sandbox::Policy>(policy) {
        Ok(policy) => start(&policy, argv),
        Err(e) => format!("the sandbox policy isn't valid: {e}"),
    };
    eprintln!("codync sandbox: {error}");
    std::process::exit(126)
}

#[cfg(unix)]
fn start(policy: &codync_sandbox::Policy, argv: &[OsString]) -> String {
    codync_sandbox::exec(policy, argv).to_string()
}

#[cfg(not(unix))]
fn start(_: &codync_sandbox::Policy, _: &[OsString]) -> String {
    codync_sandbox::probe().reason()
}
