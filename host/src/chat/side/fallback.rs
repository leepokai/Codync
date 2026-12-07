//! Safe, tool-free `OpenAI`-compatible fallback for side questions on harnesses without tool-free sessions.

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::time::Duration;

pub(super) const ENV_URL: &str = "CODYNC_SIDE_FALLBACK_URL";
pub(super) const ENV_MODEL: &str = "CODYNC_SIDE_FALLBACK_MODEL";
pub(super) const ENV_API_KEY: &str = "CODYNC_SIDE_FALLBACK_API_KEY";

const DEFAULT_MODEL: &str = "default";
const SIDE_FALLBACK_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SideFallbackConfig {
    pub endpoint: String,
    pub model: String,
    pub api_key: Option<String>,
}

impl SideFallbackConfig {
    /// Reads explicit fallback configuration from process environment variables.
    /// Returns `Ok(None)` when `CODYNC_SIDE_FALLBACK_URL` is unset or blank so nothing leaves the host silently.
    pub(super) fn from_env() -> Result<Option<Self>> {
        let url = std::env::var(ENV_URL).ok();
        let model = std::env::var(ENV_MODEL).ok();
        let api_key = std::env::var(ENV_API_KEY).ok();
        Self::from_vars(url.as_deref(), model.as_deref(), api_key.as_deref())
    }

    pub(super) fn from_vars(url: Option<&str>, model: Option<&str>, api_key: Option<&str>) -> Result<Option<Self>> {
        let Some(raw_url) = url.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let endpoint = validate_and_normalize_url(raw_url)?;
        let model = model.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_MODEL).to_owned();
        let api_key = api_key.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        Ok(Some(Self { endpoint, model, api_key }))
    }
}

fn is_loopback(url: &reqwest::Url) -> bool {
    url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    })
}

pub(super) fn validate_and_normalize_url(raw: &str) -> Result<String> {
    let mut url = reqwest::Url::parse(raw.trim()).map_err(|_| anyhow!("Invalid side fallback URL"))?;
    if !(url.scheme() == "https" || (url.scheme() == "http" && is_loopback(&url))) || url.host_str().is_none() {
        bail!("Side fallback URL must use HTTPS, or HTTP on a loopback address");
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        bail!("Side fallback URL cannot contain user information or a fragment");
    }
    let path = url.path().trim_end_matches('/');
    if path.is_empty() {
        url.set_path("/v1/chat/completions");
    } else if path.ends_with("/v1") {
        url.set_path(&format!("{path}/chat/completions"));
    } else if !path.ends_with("/chat/completions") {
        url.set_path(&format!("{path}/v1/chat/completions"));
    }
    Ok(url.into())
}

fn sanitize(text: &str, api_key: Option<&str>) -> String {
    match api_key.filter(|k| !k.is_empty()) {
        Some(key) => text.replace(key, "[REDACTED]"),
        None => text.to_owned(),
    }
}

fn build_client(loopback: bool) -> Result<reqwest::Client> {
    let mut builder =
        reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(SIDE_FALLBACK_TIMEOUT);
    if loopback {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|err| anyhow!("couldn't build HTTP client: {err}"))
}

fn extract_content(body: &Value) -> String {
    let content = &body["choices"][0]["message"]["content"];
    if let Some(text) = content.as_str() {
        return text.trim().to_owned();
    }
    if let Some(parts) = content.as_array() {
        let joined: String = parts.iter().filter_map(|part| part["text"].as_str()).collect();
        return joined.trim().to_owned();
    }
    String::new()
}

/// Calls an `OpenAI`-compatible `/v1/chat/completions` endpoint with `stream: false` and zero `tools`/`functions`.
pub(super) async fn ask_openai_compatible(cfg: &SideFallbackConfig, system: &str, user: &str) -> Result<String> {
    let parsed = reqwest::Url::parse(&cfg.endpoint)?;
    let client = build_client(is_loopback(&parsed))?;
    let payload = json!({
        "model": cfg.model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
        "stream": false,
    });
    let mut req = client.post(&cfg.endpoint).json(&payload);
    if let Some(key) = cfg.api_key.as_deref() {
        req = req.bearer_auth(key);
    }
    let api_key = cfg.api_key.as_deref();
    let mut resp = req.send().await.map_err(|err| anyhow!("{}", sanitize(&err.to_string(), api_key)))?;
    let status = resp.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|err| anyhow!("{}", sanitize(&err.to_string(), api_key)))? {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            bail!("side fallback response exceeded 2 MiB limit");
        }
        bytes.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        let body_text = sanitize(String::from_utf8_lossy(&bytes).trim(), api_key);
        if body_text.is_empty() {
            bail!("side fallback endpoint returned {status}");
        }
        bail!("side fallback endpoint returned {status}: {body_text}");
    }
    let json_body: Value = serde_json::from_slice(&bytes)
        .map_err(|err| anyhow!("invalid JSON from side fallback endpoint: {}", sanitize(&err.to_string(), api_key)))?;
    Ok(extract_content(&json_body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validation_accepts_loopback_http_and_https_and_normalizes_path() {
        assert_eq!(
            validate_and_normalize_url("http://127.0.0.1:3425").unwrap(),
            "http://127.0.0.1:3425/v1/chat/completions"
        );
        assert_eq!(
            validate_and_normalize_url("http://localhost:8080/v1/").unwrap(),
            "http://localhost:8080/v1/chat/completions"
        );
        assert_eq!(
            validate_and_normalize_url("http://[::1]:3425/v1/chat/completions").unwrap(),
            "http://[::1]:3425/v1/chat/completions"
        );
        assert_eq!(
            validate_and_normalize_url("https://api.example.com/proxy").unwrap(),
            "https://api.example.com/proxy/v1/chat/completions"
        );
    }

    #[test]
    fn url_validation_rejects_remote_http_file_userinfo_and_fragment() {
        assert!(validate_and_normalize_url("http://example.com/v1").is_err());
        assert!(validate_and_normalize_url("file:///etc/passwd").is_err());
        assert!(validate_and_normalize_url("https://user:pass@example.com/v1").is_err());
        assert!(validate_and_normalize_url("https://example.com/v1#frag").is_err());
    }

    #[test]
    fn config_from_vars_ignores_blank_url_and_defaults_model() {
        assert_eq!(SideFallbackConfig::from_vars(None, None, None).unwrap(), None);
        assert_eq!(SideFallbackConfig::from_vars(Some("   "), Some("m"), Some("k")).unwrap(), None);
        let cfg =
            SideFallbackConfig::from_vars(Some("http://127.0.0.1:3425"), Some(" "), Some(" secret ")).unwrap().unwrap();
        assert_eq!(cfg.endpoint, "http://127.0.0.1:3425/v1/chat/completions");
        assert_eq!(cfg.model, "default");
        assert_eq!(cfg.api_key.as_deref(), Some("secret"));
    }
}
