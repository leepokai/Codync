//! Where a running host finds an agent's CLI: the login shell's PATH ahead of the PATH the host started on (launchd's
//! `/usr/bin:/bin`), and [`common::PATH_FIRST`]'s folders ahead of both.

#![cfg(unix)]
use common::host::Host;
use serde_json::json;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

fn executable(file: &Path, script: &str) {
    std::fs::create_dir_all(file.parent().expect("a file in a folder")).expect("create the test folder");
    std::fs::write(file, script).expect("write the test file");
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
}

#[tokio::test]
async fn the_login_shells_folders_lead_the_hosts_own_and_path_first_leads_both() {
    let root = std::env::temp_dir().join(format!("codync-search-path-{}", uuid::Uuid::new_v4()));
    let [start, login, first] = ["start", "login", "first"].map(|d| root.join(d));
    for (dir, cli) in [(&start, "devin"), (&login, "devin"), (&login, "gemini"), (&first, "gemini")] {
        executable(&dir.join(cli), "#!/bin/sh\nexit 0\n");
    }
    // A login shell whose PATH starts with `login`: it runs the host's `-ilc` script on that PATH.
    let shell = root.join("shell");
    executable(
        &shell,
        &format!("#!/bin/sh\nPATH='{}:/usr/bin:/bin'\nexport PATH\nexec /bin/sh -c \"$2\"\n", login.display()),
    );
    let start_path = std::env::join_paths([start.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
        .expect("test paths hold no path separator");
    let host = Host::start_with(&[
        ("SHELL", shell.as_os_str()),
        ("PATH", start_path.as_os_str()),
        (common::PATH_FIRST, first.as_os_str()),
    ])
    .await;
    let backends = host.call("refreshBackends", json!({})).await;
    let path_of = |id: &str| {
        backends["backends"]
            .as_array()
            .expect("a list of agents")
            .iter()
            .find(|a| a["id"] == id)
            .expect("a known agent")["path"]
            .clone()
    };
    assert_eq!(path_of("devin"), json!(login.join("devin")), "the login shell's folder beats the host's start PATH");
    assert_eq!(path_of("gemini"), json!(first.join("gemini")), "CODYNC_PATH_FIRST beats the login shell's folder");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}
