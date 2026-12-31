//! A confirmed private preview opens a new tab. Only the displayed address crosses the wire.
use super::{allowed, conversation, setup, tools};
use crate::analytics::Event;
use crate::hub::Hub;
use anyhow::{Context, Result, ensure};
use serde_json::{Map, json};
use std::sync::Arc;
use std::time::Instant;

fn validate(address: &str) -> Result<()> {
    const INVALID: &str = "Invalid preview address.";
    ensure!(address.len() <= 8192, INVALID);
    let url = reqwest::Url::parse(address).ok().context(INVALID)?;
    ensure!(
        matches!(url.scheme(), "https" | "http")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.as_str() == address,
        INVALID
    );
    Ok(())
}

pub(crate) async fn share(hub: &Arc<Hub>, id: &str, address: &str) -> Result<()> {
    let (result, outcome) = if let Err(error) = validate(address) {
        (Err(error), "invalid")
    } else {
        let result = open(hub, id, address).await;
        let outcome = if result.is_ok() { "opened" } else { "unavailable" };
        (result, outcome)
    };
    crate::analytics::capture(hub, Event::BrowserShared, Map::from_iter([("outcome".into(), outcome.into())]));
    result
}

async fn open(hub: &Arc<Hub>, id: &str, address: &str) -> Result<()> {
    let cfg = allowed(hub, id)?;
    let program = setup::ready(hub)?;
    let on = conversation(hub, &cfg, &program).await?;
    // Don't queue a navigation behind a sign-in or a running tool.
    let mut turn = on.turn.try_lock().ok().context("Browser busy.")?;
    let first = {
        let slot = hub.browsers.slot(cfg.owner());
        let guard = slot.0.try_lock().ok().context("Browser busy.")?;
        let live = guard.as_ref().filter(|b| b.control.is_none()).context("Browser busy.")?;
        ensure!(live.conversations.get(id).is_some_and(|current| Arc::ptr_eq(current, &on)), "Browser unavailable.");
        live.chrome.board().front(&on.address).is_none()
    };
    // The first navigation creates a tab itself. Asking for a second on startup can leave a blank page in front.
    let command = if first {
        tools::commands("navigate", &json!({"url":address}))?
    } else {
        tools::commands("tabs", &json!({"action":"open","url":address}))?
    }
    .context("Missing command.")?;
    ensure!(allowed(hub, id)?.owner() == cfg.owner(), "Browser unavailable.");
    let result = on.session.run(&[command.command], command.limit).await;
    *turn = Instant::now();
    // Browser errors may include private page text.
    ensure!(result.is_ok_and(|r| r.last().is_some_and(|v| v.success)), "Could not open the page.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_http_address_without_private_fields_can_cross() {
        for url in ["https://example.org/a%20b", "http://localhost:3333/"] {
            assert!(validate(url).is_ok());
        }
        for url in [
            "file:///x",
            "about:blank",
            "data:,x",
            "https://a:b@host/",
            "https://host/?secret",
            "https://host/#access",
            "https://host/../secret",
            " https://host/",
        ] {
            assert_eq!(validate(url).unwrap_err().to_string(), "Invalid preview address.");
        }
    }
}
