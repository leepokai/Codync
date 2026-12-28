use super::{APP_POLL_TTL_MS, APP_REQUEST_TTL_MS, Stage, install, recent, release};
use anyhow::Context as _;
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use ed25519_dalek::{Signer as _, SigningKey};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Duration,
};

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("codync-update-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const GITHUB: &str = "https://github.com/leepokai/Codync/releases";

fn manifest() -> release::Release {
    release::Release {
        version: "3.0.0".into(),
        platform: "linux-arm64".into(),
        url: format!("{GITHUB}/download/v3.0.0/codync-host-linux-arm64.tar.gz"),
        sha256: "a".repeat(64),
        size: 12,
    }
}

#[test]
fn only_signed_platform_matched_manifests_are_accepted() {
    let key = SigningKey::from_bytes(&[17; 32]);
    let public = B64.encode(key.verifying_key().as_bytes());
    let signed = |release: &release::Release| {
        let bytes = serde_json::to_vec(release).unwrap();
        let signature = B64.encode(key.sign(&bytes).to_bytes());
        (bytes, signature)
    };
    let (bytes, signature) = signed(&manifest());
    assert_eq!(release::verify_manifest(&bytes, &signature, &public, "linux-arm64", GITHUB).unwrap().version, "3.0.0");
    assert!(release::verify_manifest(&bytes, &signature, &public, "macos-arm64", GITHUB).is_err());
    let mut altered = bytes.clone();
    altered[0] ^= 1;
    assert!(release::verify_manifest(&altered, &signature, &public, "linux-arm64", GITHUB).is_err());
    let other = B64.encode(SigningKey::from_bytes(&[18; 32]).verifying_key().as_bytes());
    assert!(release::verify_manifest(&bytes, &signature, &other, "linux-arm64", GITHUB).is_err());
    let mut redirected = manifest();
    redirected.url = "https://example.com/host.tar.gz".into();
    let (redirected, redirected_signature) = signed(&redirected);
    assert!(release::verify_manifest(&redirected, &redirected_signature, &public, "linux-arm64", GITHUB).is_err());
    // A dev channel build, signed with the same key, never installs on a host that follows GitHub, nor the reverse.
    let dev = "https://dev-releases.codync.dev";
    let mut dev_build = manifest();
    dev_build.url = format!("{dev}/download/v3.0.0/codync-host-linux-arm64.tar.gz");
    let (dev_build, dev_signature) = signed(&dev_build);
    assert!(release::verify_manifest(&dev_build, &dev_signature, &public, "linux-arm64", GITHUB).is_err());
    assert!(release::verify_manifest(&dev_build, &dev_signature, &public, "linux-arm64", dev).is_ok());
    assert!(release::verify_manifest(&bytes, &signature, &public, "linux-arm64", dev).is_err());
}

#[test]
fn the_update_worker_follows_the_hosts_release_channel() {
    let command = super::job_command(std::path::Path::new("/bin/codync-host"), &["update".to_owned()]);
    let channel = format!("CODYNC_RELEASES_URL={}", release::releases());
    assert!(command.get_args().any(|a| a.to_string_lossy().ends_with(&channel)));
}

fn archive(symlink: bool) -> Vec<u8> {
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gzip);
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o755);
    header.set_size(if symlink { 0 } else { 3 });
    if symlink {
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_link_name("/tmp/unrelated-executable").unwrap();
    }
    header.set_cksum();
    let contents: &[u8] = if symlink { b"" } else { b"new" };
    tar.append_data(&mut header, "codync-host-linux-arm64/codync-host", contents).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

#[test]
fn extraction_refuses_symlinks_and_only_creates_the_expected_binary() {
    let dir = Directory::new();
    let target = dir.0.join("candidate");
    assert!(release::extract(&archive(true), "linux-arm64", &target).is_err());
    assert!(!target.exists());
    assert!(release::extract(&archive(false), "macos-arm64", &target).is_err());
    release::extract(&archive(false), "linux-arm64", &target).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
    assert!(release::extract(&archive(false), "linux-arm64", &target).is_err());
}

#[test]
fn the_screen_helper_is_extracted_only_when_the_archive_carries_it() {
    let dir = Directory::new();
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gzip);
    for (name, contents) in [("codync-host", b"new"), ("codync-screen", b"scr")] {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        header.set_size(3);
        header.set_cksum();
        tar.append_data(&mut header, format!("codync-host-linux-arm64/{name}"), &contents[..]).unwrap();
    }
    let with_helper = tar.into_inner().unwrap().finish().unwrap();
    let helper = dir.0.join("helper");
    assert!(release::extract_file(&with_helper, "linux-arm64", "codync-screen", &helper).unwrap());
    assert_eq!(std::fs::read(&helper).unwrap(), b"scr");
    assert!(!release::extract_file(&archive(false), "linux-arm64", "codync-screen", &dir.0.join("none")).unwrap());
}

#[tokio::test]
async fn a_failed_health_check_restores_the_previous_binary_and_service() {
    let dir = Directory::new();
    let target = dir.0.join("host");
    let candidate = dir.0.join("candidate");
    std::fs::write(&target, b"old").unwrap();
    std::fs::write(&candidate, b"new").unwrap();
    let restored = AtomicBool::new(false);
    let result = install::replace(
        &target,
        &candidate,
        || async { Ok(()) },
        || async {
            assert_eq!(std::fs::read(&target).unwrap(), b"new");
            anyhow::bail!("new host never answered")
        },
        || async {
            assert_eq!(std::fs::read(&target).unwrap(), b"old");
            restored.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await;
    assert_eq!(Stage::of(&result.unwrap_err()), Stage::Start, "reported as a new host that didn't start");
    assert!(restored.load(Ordering::SeqCst));
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[tokio::test]
async fn failure_to_stop_the_old_host_never_replaces_its_executable() {
    let dir = Directory::new();
    let target = dir.0.join("host");
    let candidate = dir.0.join("candidate");
    std::fs::write(&target, b"old").unwrap();
    std::fs::write(&candidate, b"new").unwrap();
    let result = install::replace(
        &target,
        &candidate,
        || async { anyhow::bail!("host is still running") },
        || async { panic!("must not start the new host") },
        || async { panic!("old binary was never replaced") },
    )
    .await;
    assert_eq!(Stage::of(&result.unwrap_err()), Stage::Stop);
    assert_eq!(std::fs::read(target).unwrap(), b"old");
}

#[tokio::test]
async fn a_restore_that_fails_too_is_reported_as_the_rollback() {
    let dir = Directory::new();
    let target = dir.0.join("host");
    let candidate = dir.0.join("candidate");
    std::fs::write(&target, b"old").unwrap();
    std::fs::write(&candidate, b"new").unwrap();
    let result = install::replace(
        &target,
        &candidate,
        || async { Ok(()) },
        || async { anyhow::bail!("new host never answered") },
        || async { anyhow::bail!("old host never answered either") },
    )
    .await;
    assert_eq!(Stage::of(&result.unwrap_err()), Stage::Rollback);
}

#[test]
fn a_failure_keeps_its_stage_under_later_context_and_only_its_category_is_reported() {
    let failed: anyhow::Result<()> = Err(anyhow::anyhow!("connection reset by 10.0.0.1"));
    let error = failed.context(Stage::Download).context("installing 2.65.0").unwrap_err();
    assert_eq!(Stage::of(&error), Stage::Download);
    assert_eq!(Stage::of(&anyhow::anyhow!("no stage")), Stage::Other);
    assert_eq!(serde_json::to_value(Stage::NotAllowed).unwrap(), "not_allowed");
}

#[tokio::test]
async fn a_healthy_update_replaces_the_binary_and_removes_its_backup() {
    let dir = Directory::new();
    let target = dir.0.join("host");
    let candidate = dir.0.join("candidate");
    std::fs::write(&target, b"old").unwrap();
    std::fs::write(&candidate, b"new").unwrap();
    install::replace(
        &target,
        &candidate,
        || async { Ok(()) },
        || async { Ok(()) },
        || async { panic!("must not roll back a healthy update") },
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(target).unwrap(), b"new");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn app_and_homebrew_binaries_keep_their_installation_owner() {
    assert_eq!(
        install::method(std::path::Path::new("/Applications/Codync.app/Contents/Resources/codync-host")),
        install::Method::AppBundle
    );
    assert_eq!(
        install::method(std::path::Path::new("/opt/homebrew/Cellar/codync-host/2.2.1/bin/codync-host")),
        install::Method::Homebrew
    );
}

#[test]
fn app_requests_and_polls_count_only_while_recent() {
    let at = 1_000_000;
    for ttl in [APP_REQUEST_TTL_MS, APP_POLL_TTL_MS] {
        assert_eq!(recent(at, at + ttl - 1, ttl), Some(at));
        assert_eq!(recent(at, at + ttl, ttl), None, "an app opened later doesn't act on an old request");
        assert_eq!(recent(0, at, ttl), None, "never asked, never polled");
    }
}

#[test]
fn an_inaccessible_update_lock_does_not_keep_a_cloud_computer_awake() {
    let blocked = anyhow::Error::from(fs2::lock_contended_error()).context("busy");
    assert!(super::lock_contended(&Err(blocked)));
    let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    assert!(!super::lock_contended(&Err(denied.into())));
}

#[test]
fn a_plain_check_and_a_retry_preserve_unreported_outcomes_across_restart() {
    use super::{State, Trigger};
    let mut state = State { trigger: Some(Trigger::Device), ..State::default() };
    state.finish(Some(Stage::Download));
    // A subsequent plain check has no trigger and contributes no update outcome.
    state.trigger = None;
    state.phase = "upToDate".into();
    state.finish(None);
    state.trigger = Some(Trigger::Cli);
    state.finish(None);
    super::write("update-state.json", &state).unwrap();
    assert_eq!(super::take_finished().unwrap(), vec![(Trigger::Device, Some(Stage::Download)), (Trigger::Cli, None)]);
    assert_eq!(super::take_finished().unwrap(), vec![]);
}

/// A host whose `/health` says a restart would cut work off the first `times` it is asked: its port.
async fn busy_for(times: usize) -> u16 {
    let left = std::sync::Arc::new(AtomicUsize::new(times));
    let health = move || {
        let busy = left.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
        async move { axum::Json(serde_json::json!({"busy": busy})) }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let port = listener.local_addr().expect("its address").port();
    let app = axum::Router::new().route("/health", axum::routing::get(health));
    tokio::spawn(async move { axum::serve(listener, app).await.expect("it serves") });
    port
}

#[tokio::test]
async fn the_updater_waits_out_a_moment_when_a_restart_would_cut_work_off() {
    install::settled(busy_for(2).await, Duration::from_secs(30)).await.expect("a turn that was only starting");
    let refused = install::settled(busy_for(usize::MAX).await, Duration::ZERO).await.expect_err("a bot still works");
    assert!(refused.to_string().contains("--force"), "{refused:#}");
}

/// What the updater waits for in the tests below.
const NEW: (&str, &str, Option<&str>) = ("9.9.9", "h", Some("mac"));

/// A host that says it is starting until `ready` is set, and then runs as [`NEW`]: its port, and what ends it. As one
/// whose upgrade takes long, it says so in a success (`api::Startup`).
async fn starting_until(ready: std::sync::Arc<AtomicBool>) -> (u16, tokio::task::AbortHandle) {
    serve_health(move || {
        let (version, hash, computer) = NEW;
        let mut health = serde_json::json!({"version": version, "binaryHash": hash, "computerId": computer});
        if !ready.load(Ordering::SeqCst) {
            health["starting"] = true.into();
            health["process"] = "first".into();
        }
        health
    })
    .await
}

/// A host whose `/health` answers `health`: its port, and what ends it.
async fn serve_health(
    health: impl Fn() -> serde_json::Value + Clone + Send + Sync + 'static,
) -> (u16, tokio::task::AbortHandle) {
    let health = move || std::future::ready(axum::Json(health()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let port = listener.local_addr().expect("its address").port();
    let app = axum::Router::new().route("/health", axum::routing::get(health));
    let serves = tokio::spawn(async move { axum::serve(listener, app).await.expect("it serves") });
    (port, serves.abort_handle())
}

/// The updater's wait for [`NEW`] on `port`, once the host has said it is starting for longer than a silent one is
/// waited for.
async fn still_waiting(port: u16) -> tokio::task::JoinHandle<anyhow::Result<()>> {
    let mut waits = tokio::spawn(install::runs(port, NEW, Duration::from_millis(600), Duration::from_mins(1)));
    tokio::time::timeout(Duration::from_millis(1500), &mut waits).await.expect_err("still waited for");
    waits
}

#[tokio::test]
async fn the_updater_waits_for_a_host_that_brings_its_database_up_to_date() {
    let ready = std::sync::Arc::new(AtomicBool::new(false));
    let (port, _) = starting_until(ready.clone()).await;
    let gave_up = install::runs(port, NEW, Duration::ZERO, Duration::ZERO).await;
    assert!(gave_up.is_err(), "a host still starting isn't taken for one that runs");
    let waits = still_waiting(port).await;
    ready.store(true, Ordering::SeqCst);
    waits.await.expect("no panic").expect("it runs");
}

#[tokio::test]
async fn the_updater_gives_up_on_a_host_whose_upgrade_ends_it() {
    let (port, host) = starting_until(std::sync::Arc::default()).await;
    let waits = still_waiting(port).await;
    host.abort();
    waits.await.expect("no panic").expect_err("the old host goes back");
}

/// The service starts a host that ends while it starts again and again, and each one says it is starting.
#[tokio::test]
async fn the_updater_gives_up_on_a_host_that_starts_over_and_over() {
    let started = std::sync::Arc::new(AtomicUsize::new(0));
    let restarts = move || serde_json::json!({"starting": true, "process": started.fetch_add(1, Ordering::SeqCst)});
    let (port, _) = serve_health(restarts).await;
    let waits = install::runs(port, NEW, Duration::from_millis(600), Duration::from_mins(1));
    let gave_up = tokio::time::timeout(Duration::from_secs(10), waits).await.expect("not until the longest wait");
    gave_up.expect_err("the old host goes back");
}
