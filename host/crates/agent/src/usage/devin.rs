//! Devin's plan usage, from the CLI's saved `credentials.toml` and Devin's own account service.
//! The service is the same internal Connect endpoint the CLI uses: there is no scriptable local
//! usage report, and the public v3 consumption API is an enterprise API for `cog_` credentials,
//! not the session token `devin auth login` saves. The token is never logged.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use url::Url;

use super::reading::{self, Stage};
use super::{App, Window};

const DEFAULT_SERVER: &str = "https://server.codeium.com";
const STATUS_PATH: &str = "exa.seat_management_pb.SeatManagementService/GetUserStatus";
/// The version the CLI reports in this internal request. It is not the version of the CLI installed here.
const CLOUD_COMPAT_VERSION: &str = "1.108.2";
const READ_TIMEOUT: Duration = Duration::from_secs(15);

struct Credential {
    token: String,
    server: Url,
}

enum CredentialRead {
    SignedOut,
    Invalid,
    Found(Credential),
}

/// The default login's usage, or a login profile's when `env` points `XDG_DATA_HOME` at its slot.
pub async fn collect(env: Vec<(String, String)>) -> Option<Vec<Window>> {
    read(env).await.ok()
}

/// The same reading, telling the app whether it read or where it stopped.
pub async fn collect_reporting(app: &dyn App, guard_key: &str, env: Vec<(String, String)>) -> Option<Vec<Window>> {
    reading::guarded_for(app, guard_key, "devin", read(env)).await
}

async fn read(env: Vec<(String, String)>) -> Result<Vec<Window>, Stage> {
    let read = tokio::task::spawn_blocking(move || read_credential(&env)).await.map_err(|_| Stage::Credentials)?;
    let credential = match read {
        CredentialRead::SignedOut => return Ok(Vec::new()),
        CredentialRead::Invalid => return Err(Stage::Credentials),
        CredentialRead::Found(credential) => credential,
    };
    ask(&credential).await
}

/// The CLI left a login file here. Whether it still works only a reading tells.
pub fn login_saved() -> bool {
    credential_path(&[]).is_some_and(|path| path.is_file())
}

async fn ask(credential: &Credential) -> Result<Vec<Window>, Stage> {
    let client = reqwest::Client::builder()
        .timeout(READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Stage::Request)?;
    let body = json!({"metadata": {
        "apiKey": credential.token,
        "ideName": "devin",
        "ideVersion": CLOUD_COMPAT_VERSION,
        "extensionName": "devin",
        "extensionVersion": CLOUD_COMPAT_VERSION,
        "locale": "en",
    }});
    let response = client
        .post(endpoint(credential.server.clone()).ok_or(Stage::Request)?)
        .header("Connect-Protocol-Version", "1")
        .json(&body)
        .send()
        .await
        .map_err(|error| request_error(&error))?;
    if matches!(response.status().as_u16(), 401 | 403) {
        tracing::debug!(status = %response.status(), "devin usage login was refused");
        return Ok(Vec::new());
    }
    if !response.status().is_success() {
        tracing::debug!(status = %response.status(), "devin usage request was refused");
        return Err(Stage::Request);
    }
    let body = response.json::<Value>().await.map_err(|error| request_error(&error))?;
    parse(&body).ok_or(Stage::Parse)
}

fn request_error(error: &reqwest::Error) -> Stage {
    if error.is_timeout() {
        Stage::Timeout
    } else if error.is_decode() {
        Stage::Parse
    } else {
        Stage::Request
    }
}

fn read_credential(env: &[(String, String)]) -> CredentialRead {
    let Some(path) = credential_path(env) else { return CredentialRead::SignedOut };
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return CredentialRead::SignedOut,
        Err(_) => return CredentialRead::Invalid,
    };
    let Ok(document) = raw.parse::<toml_edit::DocumentMut>() else { return CredentialRead::Invalid };
    let token = match document.get("windsurf_api_key") {
        None => return CredentialRead::SignedOut,
        Some(item) => {
            let Some(token) = item.as_str() else { return CredentialRead::Invalid };
            token.trim().to_owned()
        }
    };
    if token.is_empty() {
        return CredentialRead::SignedOut;
    }
    let server = server_url(document.get("api_server_url").and_then(toml_edit::Item::as_str));
    CredentialRead::Found(Credential { token, server })
}

/// `env` is a login profile's environment: then only its own `XDG_DATA_HOME` counts, never the
/// computer's login. The Devin CLI follows XDG on macOS and Linux; on Windows it uses `%APPDATA%`.
fn credential_path(env: &[(String, String)]) -> Option<PathBuf> {
    if let Some(xdg) = env.iter().find(|(name, _)| name == "XDG_DATA_HOME").map(|(_, value)| value) {
        let path = PathBuf::from(xdg);
        return path.is_absolute().then(|| path.join("devin/credentials.toml"));
    }
    #[cfg(windows)]
    return dirs::data_dir().map(|dir| dir.join("devin/credentials.toml"));
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            let path = PathBuf::from(xdg);
            if path.is_absolute() {
                return Some(path.join("devin/credentials.toml"));
            }
        }
        dirs::home_dir().map(|dir| dir.join(".local/share/devin/credentials.toml"))
    }
}

fn server_url(raw: Option<&str>) -> Url {
    raw.and_then(valid_server_url).unwrap_or_else(|| Url::parse(DEFAULT_SERVER).expect("the default server is a URL"))
}

fn valid_server_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim()).ok()?;
    let host = url.host_str()?;
    let devin_host = ["codeium.com", "windsurf.com", "devin.ai"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")));
    let loopback = matches!(host, "127.0.0.1" | "localhost" | "::1");
    let scheme = (url.scheme() == "https" && devin_host) || (cfg!(test) && loopback && url.scheme() == "http");
    if !scheme
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    Some(url)
}

/// Joins the service path without letting a server URL's own path swallow it.
fn endpoint(mut base: Url) -> Option<Url> {
    if !base.path().ends_with('/') {
        let path = format!("{}/", base.path());
        base.set_path(&path);
    }
    base.join(STATUS_PATH).ok()
}

#[derive(Clone, Copy)]
struct Quota {
    remaining: f64,
    resets_at: Option<i64>,
}

/// The bars Devin reports: the shares of the daily and weekly quotas left, inverted into shares used.
/// `None`: the answer is not the schema this reader knows. A valid answer whose plan reports no quota
/// is an empty successful reading, not a failure.
fn parse(body: &Value) -> Option<Vec<Window>> {
    let user_status = body.get("userStatus")?.as_object()?;
    let empty = Value::Object(serde_json::Map::new());
    let plan_status = user_status.get("planStatus").unwrap_or(&empty).as_object()?;
    let plan_info = plan_status.get("planInfo").unwrap_or(&empty).as_object()?;
    if let Some(raw) = plan_info.get("billingStrategy") {
        let strategy = raw.as_str()?;
        if strategy != "BILLING_STRATEGY_QUOTA" {
            return Some(Vec::new());
        }
    }

    let daily = quota(plan_status, "dailyQuotaRemainingPercent", "dailyQuotaResetAtUnix").ok()?;
    let weekly = quota(plan_status, "weeklyQuotaRemainingPercent", "weeklyQuotaResetAtUnix").ok()?;
    let hide_daily = boolean(plan_info, "hideDailyQuota")?;
    let hide_weekly = boolean(plan_info, "hideWeeklyQuota")?;
    let mut windows = Vec::new();
    if hide_daily {
        // A plan that hides its daily quota still meters it. With no weekly window, the weekly row
        // carries it; the daily reset then is not the weekly one, so it is not shown.
        if !hide_weekly {
            if let Some(quota) = weekly {
                windows.push(quota_window("weekly", "Weekly", quota));
            } else if let Some(quota) = daily {
                windows.push(quota_window("weekly", "Weekly", Quota { resets_at: None, ..quota }));
            }
        }
    } else {
        if let Some(quota) = daily {
            windows.push(quota_window("daily", "Daily", quota));
        }
        if !hide_weekly && let Some(quota) = weekly {
            windows.push(quota_window("weekly", "Weekly", quota));
        }
    }

    if let Some(raw) = plan_status.get("overageBalanceMicros") {
        let micros = integer(raw)?;
        if micros > 0 {
            windows.push(Window::note(
                "extra_usage",
                "Extra usage",
                format!("${:.2} left", micros as f64 / 1_000_000.0),
            ));
        }
    }
    Some(windows)
}

/// Proto3 JSON writes integer fields as strings and omits zero values. A window with a reset but no
/// remaining share therefore has none left. A share present but unreadable is a changed schema.
fn quota(
    plan_status: &serde_json::Map<String, Value>,
    remaining_key: &str,
    reset_key: &str,
) -> Result<Option<Quota>, ()> {
    let resets_at = match plan_status.get(reset_key) {
        None => None,
        Some(raw) => Some(integer(raw).ok_or(())?.saturating_mul(1000)),
    };
    let Some(raw) = plan_status.get(remaining_key) else {
        return Ok(resets_at.map(|resets_at| Quota { remaining: 0.0, resets_at: Some(resets_at) }));
    };
    let remaining = number(raw).ok_or(())?.clamp(0.0, 100.0);
    Ok(Some(Quota { remaining, resets_at }))
}

fn quota_window(id: &str, label: &str, quota: Quota) -> Window {
    Window::new(id, label, (100.0 - quota.remaining).clamp(0.0, 100.0), quota.resets_at)
}

/// A boolean plan flag: omitted means false, present with another type means the schema changed.
fn boolean(plan_info: &serde_json::Map<String, Value>, key: &str) -> Option<bool> {
    plan_info.get(key).map_or(Some(false), Value::as_bool)
}

fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| number.as_u64().and_then(|n| i64::try_from(n).ok())),
        Value::String(text) => text.parse::<i64>().ok(),
        _ => None,
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|n| n.is_finite()),
        Value::String(text) => text.parse::<f64>().ok().filter(|n| n.is_finite()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockExt;
    use anyhow::{Result, bail};
    use futures::future::BoxFuture;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn status(plan_status: &Value) -> Value {
        json!({"userStatus": {"planStatus": plan_status}})
    }

    #[derive(Default)]
    struct Recorder {
        reports: std::sync::Mutex<Vec<Result<(), Stage>>>,
    }

    impl Recorder {
        fn reports(&self) -> Vec<Result<(), Stage>> {
            self.reports.locked().clone()
        }
    }

    /// Serializes the tests that read under the default `devin` key: the reading guard is process-wide.
    static DEFAULT_KEY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn default_key() -> std::sync::MutexGuard<'static, ()> {
        DEFAULT_KEY.lock().unwrap_or_else(|error| error.into_inner())
    }
    impl App for Recorder {
        fn start<'a>(
            &'a self,
            _: &'a str,
            _: &'a [(&'a str, &'a str)],
        ) -> BoxFuture<'a, Result<super::super::Started>> {
            Box::pin(async { bail!("Devin's reader doesn't start an agent") })
        }

        fn kept_session(&self, _: &str) -> Option<String> {
            None
        }

        fn keep_session(&self, _: &str, _: &str) -> Result<()> {
            Ok(())
        }

        fn report(&self, agent: &str, check: Result<(), Stage>) {
            assert_eq!(agent, "devin");
            self.reports.locked().push(check);
        }
    }

    #[test]
    fn a_quota_plan_reports_daily_and_weekly_shares_used() {
        let body = status(&json!({
            "planInfo": {"planName": "Pro", "billingStrategy": "BILLING_STRATEGY_QUOTA"},
            "dailyQuotaRemainingPercent": 90,
            "weeklyQuotaRemainingPercent": "93",
            "dailyQuotaResetAtUnix": "1793000000",
            "weeklyQuotaResetAtUnix": 1793600000i64,
        }));
        let windows = parse(&body).unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!((windows[0].id.as_str(), windows[0].label.as_str()), ("daily", "Daily"));
        assert!((windows[0].percent - 10.0).abs() < 1e-9);
        assert_eq!(windows[0].resets_at, Some(1_793_000_000_000));
        assert!((windows[1].percent - 7.0).abs() < 1e-9);
        assert_eq!(windows[1].resets_at, Some(1_793_600_000_000));
    }

    #[test]
    fn proto3s_missing_zero_remaining_means_the_window_is_used_up() {
        let body = status(&json!({
            "weeklyQuotaRemainingPercent": 50,
            "dailyQuotaResetAtUnix": "1793000000",
            "weeklyQuotaResetAtUnix": "1793600000"
        }));
        let windows = parse(&body).unwrap();
        assert_eq!(windows[0].id, "daily");
        assert!((windows[0].percent - 100.0).abs() < f64::EPSILON);
        assert!((windows[1].percent - 50.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_hidden_daily_quota_with_no_weekly_window_is_the_weekly_row_without_its_reset() {
        let body = status(&json!({
            "planInfo": {"hideDailyQuota": true},
            "dailyQuotaRemainingPercent": 25,
            "dailyQuotaResetAtUnix": "1793000000"
        }));
        let windows = parse(&body).unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!((windows[0].id.as_str(), windows[0].label.as_str()), ("weekly", "Weekly"));
        assert!((windows[0].percent - 75.0).abs() < 1e-9);
        assert_eq!(windows[0].resets_at, None, "a daily reset is not the weekly one");

        let both = status(&json!({
            "planInfo": {"hideDailyQuota": true},
            "dailyQuotaRemainingPercent": 25,
            "weeklyQuotaRemainingPercent": 60,
            "weeklyQuotaResetAtUnix": "1793600000"
        }));
        let windows = parse(&both).unwrap();
        assert_eq!(windows.len(), 1);
        assert!((windows[0].percent - 40.0).abs() < 1e-9);
        assert_eq!(windows[0].resets_at, Some(1_793_600_000_000));
    }

    #[test]
    fn hidden_weekly_quota_is_not_shown_or_invented() {
        let body = status(&json!({
            "planInfo": {"hideWeeklyQuota": true},
            "dailyQuotaRemainingPercent": 75,
            "weeklyQuotaRemainingPercent": 20
        }));
        let windows = parse(&body).unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].id, "daily");
        assert!((windows[0].percent - 25.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_positive_overage_balance_is_a_note() {
        let body = status(&json!({"weeklyQuotaRemainingPercent": 80, "overageBalanceMicros": "4234567"}));
        let windows = parse(&body).unwrap();
        assert_eq!(windows[1].text.as_deref(), Some("$4.23 left"));
        let zero = status(&json!({"weeklyQuotaRemainingPercent": 80, "overageBalanceMicros": 0}));
        assert_eq!(parse(&zero).unwrap().len(), 1, "proto3 omits zero; an explicit one is not a balance");
    }

    #[test]
    fn malformed_quota_fields_are_a_changed_schema() {
        assert_eq!(parse(&json!({})), None);
        assert_eq!(parse(&status(&json!({"dailyQuotaRemainingPercent": "lots"}))), None);
        assert_eq!(parse(&status(&json!({"weeklyQuotaResetAtUnix": "soon"}))), None);
        assert_eq!(parse(&status(&json!({"overageBalanceMicros": "some"}))), None);
        assert_eq!(parse(&status(&json!({"planInfo": {"billingStrategy": 1}}))), None);
        assert_eq!(parse(&status(&json!({"planInfo": {"hideDailyQuota": "true"}}))), None);
        assert_eq!(parse(&status(&json!({"planInfo": {"hideWeeklyQuota": "true"}}))), None);
    }

    #[test]
    fn a_non_quota_billing_plan_is_signed_in_but_has_no_quota_reading() {
        let body = status(&json!({
            "planInfo": {"billingStrategy": "BILLING_STRATEGY_CREDITS"},
            "weeklyQuotaRemainingPercent": 80
        }));
        assert_eq!(parse(&body), Some(vec![]));
        assert_eq!(parse(&status(&json!({"planInfo": {"billingStrategy": "BILLING_STRATEGY_QUOTA"}}))), Some(vec![]));
    }

    #[test]
    fn credential_paths_use_only_the_profile_xdg_folder_when_one_is_given() {
        let root = if cfg!(windows) { "C:\\profile\\data" } else { "/profile/data" };
        let env = vec![("XDG_DATA_HOME".to_owned(), root.to_owned())];
        assert_eq!(credential_path(&env), Some(PathBuf::from(root).join("devin/credentials.toml")));
        let relative = vec![("XDG_DATA_HOME".to_owned(), "profile/data".to_owned())];
        assert_eq!(credential_path(&relative), None);
    }

    #[test]
    fn credentials_parse_without_exposing_their_token() {
        let root = std::env::temp_dir().join(format!("codync-devin-usage-{}", uuid::Uuid::new_v4()));
        let dir = root.join("data/devin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("credentials.toml"),
            "windsurf_api_key = \"devin-session-token$test\"\napi_server_url = \"https://server.codeium.com\"\n",
        )
        .unwrap();
        let env = vec![("XDG_DATA_HOME".to_owned(), root.join("data").to_string_lossy().into_owned())];
        let CredentialRead::Found(credential) = read_credential(&env) else { panic!("the credential reads") };
        assert_eq!(credential.server.as_str(), "https://server.codeium.com/");
        assert_eq!(credential.token, "devin-session-token$test");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_stand_in_or_malformed_credential_never_reaches_the_network() {
        let root = std::env::temp_dir().join(format!("codync-devin-usage-{}", uuid::Uuid::new_v4()));
        let dir = root.join("data/devin");
        std::fs::create_dir_all(&dir).unwrap();
        let env = vec![("XDG_DATA_HOME".to_owned(), root.join("data").to_string_lossy().into_owned())];
        std::fs::write(dir.join("credentials.toml"), "stand-in = true\n").unwrap();
        assert!(matches!(read_credential(&env), CredentialRead::SignedOut), "no token: signed out, no request");
        std::fs::write(dir.join("credentials.toml"), "not [toml\n").unwrap();
        assert!(matches!(read_credential(&env), CredentialRead::Invalid), "malformed TOML fails the check");
        std::fs::write(dir.join("credentials.toml"), "windsurf_api_key = 123\n").unwrap();
        assert!(
            matches!(read_credential(&env), CredentialRead::Invalid),
            "a malformed credential shape fails the check"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn server_urls_are_limited_to_https_without_userinfo_or_extras() {
        assert!(valid_server_url("https://server.codeium.com").is_some());
        assert!(valid_server_url("https://server.devin.ai").is_some());
        assert!(valid_server_url("https://example.com").is_none(), "the token goes only to Devin's services");
        assert!(valid_server_url("http://server.codeium.com").is_none());
        assert!(valid_server_url("https://user@server.codeium.com").is_none());
        assert!(valid_server_url("https://server.codeium.com/base").is_none());
        assert!(valid_server_url("https://server.codeium.com/?x=1").is_none());
        assert!(valid_server_url("http://127.0.0.1:1234").is_some(), "loopback HTTP is only for tests");
    }

    async fn serve_once(status: &str, body: &str) -> (Url, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (status, body) = (status.to_owned(), body.to_owned());
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            let needed = loop {
                let read = socket.read(&mut chunk).await.unwrap();
                assert!(read > 0, "the client closed before its request finished");
                request.extend_from_slice(&chunk[..read]);
                if let Some(head) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let head = head + 4;
                    let text = String::from_utf8_lossy(&request[..head]);
                    let length = text
                        .lines()
                        .filter_map(|line| line.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if request.len() >= head + length {
                        break request;
                    }
                }
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&needed).into_owned()
        });
        (Url::parse(&format!("http://{address}")).unwrap(), task)
    }

    fn login_env(server: &Url) -> (PathBuf, Vec<(String, String)>) {
        let root = std::env::temp_dir().join(format!("codync-devin-usage-{}", uuid::Uuid::new_v4()));
        let dir = root.join("data/devin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("credentials.toml"),
            format!(
                "windsurf_api_key = \"devin-session-token$test\"\napi_server_url = \"{}\"\n",
                server.as_str().trim_end_matches('/')
            ),
        )
        .unwrap();
        let env = vec![("XDG_DATA_HOME".to_owned(), root.join("data").to_string_lossy().into_owned())];
        (root, env)
    }

    async fn collect_against(server: Url) -> Option<Vec<Window>> {
        let (root, env) = login_env(&server);
        let windows = collect(env).await;
        let _ = std::fs::remove_dir_all(root);
        windows
    }

    #[tokio::test]
    async fn a_live_shaped_answer_is_read_through_the_connect_endpoint() {
        let _key = default_key();
        let body = status(&json!({
            "planInfo": {"planName": "Pro", "billingStrategy": "BILLING_STRATEGY_QUOTA"},
            "dailyQuotaRemainingPercent": 90,
            "weeklyQuotaRemainingPercent": 93,
            "dailyQuotaResetAtUnix": "1793000000",
            "weeklyQuotaResetAtUnix": "1793600000"
        }))
        .to_string();
        let (server, task) = serve_once("200 OK", &body).await;
        let (root, env) = login_env(&server);
        let app = Recorder::default();
        let windows = collect_reporting(&app, "devin", env).await.unwrap();
        let request = task.await.unwrap();
        let _ = std::fs::remove_dir_all(root);
        assert_eq!(app.reports(), [Ok(())]);
        assert!((windows[0].percent - 10.0).abs() < 1e-9);
        assert!((windows[1].percent - 7.0).abs() < 1e-9);
        assert!(request.starts_with("POST /exa.seat_management_pb.SeatManagementService/GetUserStatus HTTP/1.1"));
        assert!(request.to_ascii_lowercase().contains("connect-protocol-version: 1"));
        assert!(request.contains("\"apiKey\":\"devin-session-token$test\""), "the CLI authenticates in metadata");
    }

    #[tokio::test]
    async fn a_refused_login_clears_the_reading_but_a_server_failure_keeps_it() {
        let _key = default_key();
        for status in ["401 Unauthorized", "403 Forbidden"] {
            let (server, task) = serve_once(status, "{}").await;
            let windows = collect_against(server).await;
            let _ = task.await.unwrap();
            assert_eq!(windows, Some(vec![]), "a revoked login is not out of date: it is signed out");
        }

        let (server, task) = serve_once("500 Internal Server Error", "{}").await;
        let (root, env) = login_env(&server);
        let app = Recorder::default();
        assert_eq!(collect_reporting(&app, "devin", env).await, None);
        let _ = task.await.unwrap();
        let _ = std::fs::remove_dir_all(root);
        assert_eq!(app.reports(), [Err(Stage::Request)]);
    }

    #[tokio::test]
    async fn credential_and_answer_failures_report_their_safe_category() {
        let _key = default_key();
        let root = std::env::temp_dir().join(format!("codync-devin-usage-{}", uuid::Uuid::new_v4()));
        let dir = root.join("data/devin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("credentials.toml"), "not [toml\n").unwrap();
        let env = vec![("XDG_DATA_HOME".to_owned(), root.join("data").to_string_lossy().into_owned())];
        let app = Recorder::default();
        assert_eq!(collect_reporting(&app, "devin", env).await, None);
        assert_eq!(app.reports(), [Err(Stage::Credentials)]);
        let _ = std::fs::remove_dir_all(root);

        let (server, task) = serve_once("200 OK", "not json").await;
        let (root, env) = login_env(&server);
        let app = Recorder::default();
        assert_eq!(collect_reporting(&app, "devin", env).await, None);
        let _ = task.await.unwrap();
        let _ = std::fs::remove_dir_all(root);
        assert_eq!(app.reports(), [Err(Stage::Parse)]);
    }

    #[tokio::test]
    async fn no_saved_credential_is_a_successful_empty_reading() {
        let root = std::env::temp_dir().join(format!("codync-devin-usage-{}", uuid::Uuid::new_v4()));
        let env = vec![("XDG_DATA_HOME".to_owned(), root.to_string_lossy().into_owned())];
        assert_eq!(collect(env).await, Some(vec![]));
    }

    #[tokio::test]
    async fn a_busy_default_key_skips_the_reading_without_reporting() {
        let _key = default_key();
        let body = status(&json!({
            "planInfo": {"planName": "Pro", "billingStrategy": "BILLING_STRATEGY_QUOTA"},
            "weeklyQuotaRemainingPercent": 93,
            "weeklyQuotaResetAtUnix": "1793000000"
        }))
        .to_string();
        let (server, _task) = serve_once("200 OK", &body).await;
        let (root, env) = login_env(&server);
        let app = Recorder::default();
        let _reading = reading::Reading::start("devin").expect("nothing is reading devin");
        assert_eq!(collect_reporting(&app, "devin", env).await, None);
        assert!(app.reports().is_empty(), "a skipped reading reports nothing");
        drop(_reading);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_busy_profile_key_does_not_block_another_profile() {
        let body = status(&json!({
            "planInfo": {"planName": "Pro", "billingStrategy": "BILLING_STRATEGY_QUOTA"},
            "weeklyQuotaRemainingPercent": 93,
            "weeklyQuotaResetAtUnix": "1793000000"
        }))
        .to_string();
        let (server, task) = serve_once("200 OK", &body).await;
        let (root, env) = login_env(&server);
        let app = Recorder::default();
        let _reading = reading::Reading::start(&reading::profile_key("devin", "p1")).expect("nothing is reading p1");
        let windows = collect_reporting(&app, &reading::profile_key("devin", "p2"), env).await;
        assert!(windows.is_some_and(|w| !w.is_empty()));
        assert_eq!(app.reports(), [Ok(())]);
        drop(_reading);
        let _ = task.await.unwrap();
        let _ = std::fs::remove_dir_all(root);
    }
}
