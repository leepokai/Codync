use super::*;

#[test]
fn a_chrome_that_didnt_start_says_why() {
    for (said, failure) in [
        ("chrome: error while loading shared libraries: libnss3.so: cannot open", Failure::MissingLibraries),
        ("FATAL:zygote_host_impl_linux.cc No usable sandbox!", Failure::NoSandbox),
        ("Running as root without --no-sandbox is not supported.", Failure::NoSandbox),
        ("", Failure::WontStart),
    ] {
        assert_eq!(why(said), failure, "{said}");
    }
}

#[test]
fn only_cookies_that_end_with_the_browser_are_kept_beside_it() {
    let cookie = json!({"name": "sid", "value": "1", "domain": "a.test", "path": "/", "session": true, "expires": -1, "size": 4});
    assert_eq!(session_cookie(&cookie), Some(json!({"name": "sid", "value": "1", "domain": "a.test", "path": "/"})));
    assert_eq!(session_cookie(&json!({"name": "sid", "session": false})), None);
}

#[tokio::test]
async fn a_program_that_ends_at_once_is_a_failure_to_start() {
    let profile = std::env::temp_dir().join(format!("codync-browser-{}", uuid::Uuid::new_v4()));
    let program = std::env::current_exe().unwrap();
    let error = Chrome::start(&program, &profile, &profile).await.err().unwrap();
    assert_eq!(Failure::of(&error), Some(Failure::WontStart));
    std::fs::remove_dir_all(profile).unwrap();
}
