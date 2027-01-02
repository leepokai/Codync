//! A computer two people use: a host may hear from another user's program. Runs that program as `nobody`, so only where
//! `sudo` asks for no password (CI's computers don't).
#![cfg(unix)]

use std::process::{Command, Stdio};

/// Starts `program` as another user of this computer; none when that takes a password.
fn as_another_user(program: &str) -> Option<Command> {
    let sudo = |program: &str| {
        let mut sudo = Command::new("sudo");
        sudo.args(["-n", "-u", "nobody", program]).current_dir("/").stdin(Stdio::null());
        sudo
    };
    if sudo("true").stderr(Stdio::null()).status().is_ok_and(|status| status.success()) {
        return Some(sudo(program));
    }
    eprintln!("skipped: starting a program as another user takes a password here");
    None
}

#[tokio::test]
async fn a_host_answers_only_its_own_users_programs() {
    let Some(mut curl) = as_another_user("curl") else { return };
    let host = common::host::Host::start().await;
    let (key, url) = (format!("Authorization: Bearer {}", host.token), format!("{}/api/devices", host.base));
    let call = ["-s", "-w", "\n%{http_code}", "-H", &key, "-d", "{}", &url];
    let said = |curl: &mut Command| {
        let out = curl.args(call).output().expect("curl runs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let (theirs, own) = (said(&mut curl), said(&mut Command::new("curl")));
    assert!(own.ends_with("\n200"), "this user's own program: {own}");
    assert!(theirs.ends_with("\n403") && theirs.contains("its own user runs"), "another user's: {theirs}");
}
