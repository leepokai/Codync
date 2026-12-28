//! What a test's host goes without. Its agents run on this computer's real logins, so it leaves out what would have
//! them act for the user without anyone asking. A test that is about one of these turns it on by its variable.

use crate::environment::Environment;
use crate::service;
use std::path::Path;

/// Whether the host starts agents on its own clock, with nobody asking: the lead's check-in, dreaming on a bot gone
/// quiet or once a day, compacting an idle chat. A test's host doesn't. What someone asked for runs there too: a routine
/// they made, a test run of a routine, a new session's dream. A test of the clock itself turns it on
/// (`CODYNC_BUILT_IN_SCHEDULES=on`), its bots on a scripted agent first.
pub fn built_in_schedules() -> bool {
    has("CODYNC_BUILT_IN_SCHEDULES")
}

/// Whether agents get their harness's own MCP servers beside Codync's: what the user set up there, and their account's
/// connectors, which act on the user's real accounts. On a test's host they don't (`agent::own_servers`), unless the
/// test is about those servers (`CODYNC_USER_MCP_SERVERS=on`).
pub fn users_mcp_servers() -> bool {
    has("CODYNC_USER_MCP_SERVERS")
}

/// Whether the browser of bots is downloaded (230 MB) when a switch asks for it. A test's host says the download failed
/// instead, unless the test is about the real one (`CODYNC_BROWSER_DOWNLOAD=on`); one already in its folder works.
pub fn downloads_the_browser() -> bool {
    has("CODYNC_BROWSER_DOWNLOAD")
}

/// Whether this host has what a test's host goes without: any other host does, a test's when `variable` is `on`.
fn has(variable: &str) -> bool {
    std::env::var(variable).is_ok_and(|value| value == "on")
        || !is_tests(Environment::current(), &service::data_dir(), &service::home())
}

/// Whether a host of `environment` on `data` is a test's: a development build on data of its own (a worktree's sandbox,
/// an end-to-end test's), not the installed Codync Dev's.
fn is_tests(environment: Environment, data: &Path, home: &Path) -> bool {
    environment == Environment::Dev && data != home.join(environment.data_folder())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_development_build_on_data_of_its_own_is_a_tests_host() {
        let tests = |environment, data| is_tests(environment, Path::new(data), Path::new("/home/ann"));
        assert!(tests(Environment::Dev, "/home/ann/.codync-dev-fix-login"), "a worktree's sandbox");
        assert!(tests(Environment::Dev, "/tmp/codync-routines-e2e-1"), "an end-to-end test's");
        assert!(!tests(Environment::Dev, "/home/ann/.codync-dev"), "the installed Codync Dev");
        assert!(!tests(Environment::Main, "/home/ann/.codync"));
        assert!(!tests(Environment::Main, "/srv/codync"), "a released Codync the user keeps elsewhere");
    }
}
