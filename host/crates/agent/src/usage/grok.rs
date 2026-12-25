//! Grok's plan: the `x.ai/billing` extension on its ACP server, which asks xAI itself, with no
//! session and no prompt. Signed out or on an API key, it answers with an error.
//! Field names are from the 1.0.75 binary; no signed-in computer has run it yet.

use serde_json::{Value, json};
use std::time::Duration;

use super::reading::{self, Stage};
use super::{App, Started, Window, acp_read, iso_ms};

const READ_TIMEOUT: Duration = Duration::from_secs(20);

pub async fn collect(app: &dyn App) -> Option<Vec<Window>> {
    reading::guarded(app, "grok", read(app)).await
}

async fn read(app: &dyn App) -> Result<Vec<Window>, Stage> {
    let Started { acp, inbox: _inbox, .. } = acp_read::start(app, "grok").await?;
    // ACP's extension methods take a leading underscore, which not every build expects.
    let ask = async {
        match acp.request("x.ai/billing", json!({})).await {
            Ok(reply) => Ok(reply),
            Err(first) => acp.request("_x.ai/billing", json!({})).await.map_err(|second| refusal(&first, &second)),
        }
    };
    let reply = tokio::time::timeout(READ_TIMEOUT, ask).await;
    acp.kill().await;
    let reply = reply.map_err(|_| Stage::Timeout)??;
    let windows = parse(&reply);
    if windows.is_empty() {
        tracing::debug!(fields = ?acp_read::fields(&reply), "Grok's billing reply has no reading");
        Err(Stage::Parse)
    } else {
        Ok(windows)
    }
}

/// Where both billing names were refused: signed out, or on an API key (`Authentication required to fetch billing
/// data`, 1.0.117), is no plan to read, not a failure.
fn refusal(first: &anyhow::Error, second: &anyhow::Error) -> Stage {
    tracing::debug!(first = format!("{first:#}"), second = format!("{second:#}"), "Grok refused its billing request");
    if [first, second].into_iter().any(crate::acp::needs_sign_in) { Stage::SignedOut } else { Stage::Prompt }
}

fn parse(reply: &Value) -> Vec<Window> {
    let config = &reply["config"];
    let mut windows = Vec::new();
    if let Some(used) = config["creditUsagePercent"].as_f64().filter(|used| used.is_finite()) {
        let period = &config["currentPeriod"];
        let resets = period["end"].as_str().and_then(iso_ms);
        let kind = period["type"].as_str().unwrap_or_default();
        let label = if kind.ends_with("WEEKLY") {
            "Weekly"
        } else if kind.ends_with("MONTHLY") {
            "Monthly"
        } else {
            "Subscription"
        };
        windows.push(Window::new("plan", label, used.clamp(0.0, 100.0), resets));
    }
    // In cents, as `{"val": N}`.
    if let Some(cents) = config["prepaidBalance"]["val"].as_f64().filter(|cents| cents.is_finite() && *cents > 0.0) {
        windows.push(Window::note("prepaid", "Prepaid", format!("${:.2}", cents / 100.0)));
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_reads_as_the_share_used_with_its_prepaid_balance() {
        let w = parse(&json!({"config": {
            "creditUsagePercent": 42.5,
            "currentPeriod": {"type": "USAGE_PERIOD_TYPE_WEEKLY", "start": "2026-11-01T00:00:00Z", "end": "2026-11-08T00:00:00Z"},
            "prepaidBalance": {"val": 1250}
        }}));
        assert_eq!(w[0].label, "Weekly");
        assert!((w[0].percent - 42.5).abs() < 1e-9);
        assert!(w[0].resets_at.is_some());
        assert_eq!(w[1].text.as_deref(), Some("$12.50"));
    }

    #[test]
    fn nothing_recognizable_is_no_reading() {
        assert_eq!(parse(&json!({})), []);
        assert_eq!(parse(&json!({"config": {"prepaidBalance": {"val": 0}}})), []);
    }

    /// Starts the fake ACP agent, `signed_out` or not.
    struct FixtureApp {
        signed_out: bool,
        log: std::path::PathBuf,
    }

    impl App for FixtureApp {
        fn start<'a>(
            &'a self,
            _: &'a str,
            _: &'a [(&'a str, &'a str)],
        ) -> futures::future::BoxFuture<'a, anyhow::Result<Started>> {
            Box::pin(async move {
                let fixture =
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage_command_agent.py");
                let env = [
                    ("USAGE_AGENT_LOG".to_owned(), self.log.to_string_lossy().into_owned()),
                    ("USAGE_AGENT_COMMAND".to_owned(), "usage".to_owned()),
                    ("USAGE_AGENT_SIGNED_OUT".to_owned(), if self.signed_out { "1" } else { "0" }.to_owned()),
                ];
                let (acp, inbox) =
                    crate::acp::Acp::spawn(&crate::shell::python(&fixture), env!("CARGO_MANIFEST_DIR"), &env)?;
                let init = acp.request("initialize", json!({"protocolVersion": 1})).await?;
                Ok(Started { acp, inbox, init, dir: std::env::temp_dir() })
            })
        }

        fn kept_session(&self, _: &str) -> Option<String> {
            None
        }

        fn keep_session(&self, _: &str, _: &str) -> anyhow::Result<()> {
            Ok(())
        }

        fn report(&self, _: &str, _: Result<(), Stage>) {}
    }

    async fn read_as(signed_out: bool) -> Result<Vec<Window>, Stage> {
        let log = std::env::temp_dir().join(format!("codync-grok-usage-{}.log", uuid::Uuid::new_v4()));
        let outcome = read(&FixtureApp { signed_out, log: log.clone() }).await;
        let _ = std::fs::remove_file(&log);
        outcome
    }

    #[tokio::test]
    async fn a_signed_in_plan_is_read() {
        let windows = read_as(false).await.expect("the plan");
        assert_eq!(windows[0].label, "Weekly");
    }

    #[tokio::test]
    async fn a_billing_request_refused_for_sign_in_is_a_skipped_reading() {
        let stage = read_as(true).await.expect_err("nothing to read signed out or on an API key");
        assert_eq!(serde_json::to_value(stage).unwrap(), json!("signed_out"), "the reason the app reports");
    }
}
