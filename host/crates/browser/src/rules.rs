//! What a client of the switchboard may ask of Chrome. The debugging protocol can read local files, write downloads
//! anywhere and open Chrome's own pages, so whatever isn't known to be needed is refused.

use serde_json::Value;
use serde_json::value::RawValue;
use std::path::{Path, PathBuf};

const DOMAINS: [&str; 19] = [
    "Accessibility",
    "CSS",
    "DOM",
    "DOMDebugger",
    "DOMSnapshot",
    "DOMStorage",
    "Emulation",
    "IO",
    "Input",
    "Inspector",
    "Log",
    "Network",
    "Overlay",
    "Page",
    "Performance",
    "Preload",
    "Runtime",
    "Storage",
    "Target",
];

const BROWSER: [&str; 3] = ["Browser.getVersion", "Browser.getWindowForTarget", "Browser.setContentsSize"];

/// Refused inside an allowed domain: `sendMessageToTarget` wraps a request these rules would not see, and the others
/// tell what the user sent in a form, open a way around the switchboard, choose where downloads go, or break the
/// browser for everyone on it.
const REFUSED: [&str; 8] = [
    "Network.getRequestPostData",
    "Page.crash",
    "Page.setDownloadBehavior",
    "Target.attachToBrowserTarget",
    "Target.exposeDevToolsProtocol",
    "Target.openDevTools",
    "Target.sendMessageToTarget",
    "Target.setRemoteLocations",
];

/// What a client may still ask while the user has the browser: what keeps its picture of the tabs right, nothing that
/// reads or changes a page.
const WHILE_HELD: [&str; 8] = [
    "Browser.getVersion",
    "Page.getFrameTree",
    "Runtime.runIfWaitingForDebugger",
    "Target.attachToTarget",
    "Target.detachFromTarget",
    "Target.getTargets",
    "Target.setAutoAttach",
    "Target.setDiscoverTargets",
];

/// How the names of the `Page` events told meanwhile start: where a page is, and that a dialog opened or closed.
const PAGE_WHILE_HELD: [&str; 6] = ["domContent", "frame", "javascriptDialog", "lifecycle", "load", "navigated"];

pub(crate) fn known(method: &str) -> bool {
    let domain = method.split('.').next().unwrap_or_default();
    BROWSER.contains(&method) || (DOMAINS.contains(&domain) && !REFUSED.contains(&method))
}

pub(crate) fn allowed_while_held(method: &str) -> bool {
    method.ends_with(".enable") || WHILE_HELD.contains(&method)
}

/// Whether an event may reach a client while the user has the browser: not what a page sends, says or shows then.
pub(crate) fn told_while_held(event: &str) -> bool {
    let (domain, name) = event.split_once('.').unwrap_or_default();
    match domain {
        "Page" => PAGE_WHILE_HELD.iter().any(|told| name.starts_with(told)),
        "Runtime" => name.starts_with("executionContext"),
        "Target" | "Inspector" => true,
        _ => false,
    }
}

/// A dialog's event without its texts, the user's answer among them.
pub(crate) fn without_words(event: &str, params: &RawValue) -> Option<Box<RawValue>> {
    event.strip_prefix("Page.javascriptDialog")?;
    let mut params: Value = serde_json::from_str(params.get()).unwrap_or_default();
    for words in ["message", "defaultPrompt", "userInput"] {
        if let Some(words) = params.get_mut(words) {
            *words = "".into();
        }
    }
    serde_json::value::to_raw_value(&params).ok()
}

/// Whether [`check`] looks into this request's parameters.
pub(crate) fn has_checked_params(method: &str) -> bool {
    matches!(
        method,
        "Page.navigate"
            | "Target.createTarget"
            | "Network.loadNetworkResource"
            | "DOM.setFileInputFiles"
            | "Input.dispatchDragEvent"
    )
}

/// The addresses and files a request names: a page gets only files of `uploads`.
pub(crate) fn check(method: &str, params: &Value, uploads: &Path) -> Result<(), &'static str> {
    match method {
        "Page.navigate" | "Target.createTarget" | "Network.loadNetworkResource" => {
            let url = params["url"].as_str().unwrap_or_default();
            // A new tab without an address is a blank one.
            if web(url) || (url.is_empty() && method == "Target.createTarget") {
                Ok(())
            } else {
                Err("Only http and https addresses can be opened")
            }
        }
        "DOM.setFileInputFiles" => files(&params["files"], uploads),
        "Input.dispatchDragEvent" => files(&params["data"]["files"], uploads),
        _ => Ok(()),
    }
}

fn web(url: &str) -> bool {
    let url = read(url);
    url.eq_ignore_ascii_case("about:blank") || matches!(scheme(&url).as_deref(), Some("http" | "https" | "data"))
}

/// Whether `url` is a page of the web.
pub(crate) fn web_page(url: &str) -> bool {
    matches!(scheme(&read(url)).as_deref(), Some("http" | "https"))
}

/// Read as Chrome reads an address: spaces and control characters around it, and tabs and line breaks in it, don't
/// count.
fn read(url: &str) -> String {
    url.trim_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect()
}

fn scheme(url: &str) -> Option<String> {
    url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase())
}

fn files(named: &Value, folder: &Path) -> Result<(), &'static str> {
    let refused = Err("Only files handed to the browser can be uploaded");
    let named = match named {
        Value::Null => return Ok(()),
        Value::Array(named) => named,
        _ => return refused,
    };
    let Some(folder) = real(folder) else { return refused };
    let inside = |file: &Value| file.as_str().and_then(|f| real(Path::new(f))).is_some_and(|f| f.starts_with(&folder));
    if named.iter().all(inside) { Ok(()) } else { refused }
}

fn real(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok()
}

#[cfg(test)]
mod tests;
