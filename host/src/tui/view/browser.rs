//! The browser this computer's bots can get, as the host's `browser` says it: whether there is one for it, and how its
//! download goes.
use crate::tui::l10n::{fill, tr};
use serde_json::Value;

/// A bot's browser can be turned on here. An older host has none (null).
pub(in crate::tui) fn supported(browser: &Value) -> bool {
    browser["supported"] == true
}

/// Its download failed, and can be tried again.
pub(in crate::tui) fn failed(browser: &Value) -> bool {
    browser["setup"]["state"] == "failed"
}

/// How it is while a bot's is on, translated; none once it is ready.
pub(in crate::tui) fn state(browser: &Value) -> Option<String> {
    let setup = &browser["setup"];
    match setup["state"].as_str()? {
        "downloading" => {
            let percent = setup["percent"].as_u64().unwrap_or_default().to_string();
            Some(fill(&tr("Downloading the browser: {percent}%"), &[("percent", &percent)]))
        }
        "failed" => Some(tr(setup["text"].as_str().unwrap_or("The browser didn't start.")).into_owned()),
        _ => None,
    }
}

/// What the switch gives, or why it can't be turned on, translated.
pub(in crate::tui) fn note(browser: &Value) -> String {
    if !supported(browser) {
        return tr("There's no browser for this kind of computer.").into_owned();
    }
    let gives = tr("A browser of its own for this bot, with its own sign-ins. Yours is never touched.");
    if browser["setup"]["state"] == "missing" {
        return format!("{gives} {}", tr("The first time, this computer downloads it (about 230 MB)."));
    }
    gives.into_owned()
}

/// The terminal can show where a bot is, but only the graphical apps can take over its tab.
pub(super) fn site(browser: &Value, id: &str) -> Option<String> {
    let tab = browser["open"].as_array()?.iter().find(|tab| tab["botId"] == id)?;
    let mut label = tr("Browser").into_owned();
    if let Some(site) = tab["site"].as_str() {
        label.push_str(" · ");
        label.push_str(site);
    }
    if tab["asks"] == true {
        label.push_str(" · ");
        label.push_str(&tr("Needs you"));
    }
    Some(label)
}

#[test]
fn a_browser_is_only_shown_on_the_chat_that_has_its_tab() {
    let browser = serde_json::json!({"open": [{"botId": "thread", "site": "example.org", "asks": true}]});
    assert!(site(&browser, "thread").unwrap().contains("example.org"));
    assert!(site(&browser, "main").is_none());
    assert!(site(&Value::Null, "thread").is_none());
}
