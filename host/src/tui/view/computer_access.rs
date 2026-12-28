//! What the computer can do for bots and for people viewing it, as the host's `capabilities` say. The system's permissions
//! are granted on the computer's desktop.
use crate::tui::l10n::tr;
use serde_json::Value;

/// How one capability is, and why when it isn't ready, both translated.
pub(in crate::tui) struct Line {
    pub(in crate::tui) value: String,
    pub(in crate::tui) why: Option<String>,
}

const SET_UP: &str = "Set it up on that computer: Settings → Computer access";

fn capability<'a>(screen: &'a Value, feature: &str) -> Option<&'a Value> {
    screen["capabilities"].as_array()?.iter().find(|c| c["feature"] == feature)
}

/// *Use the computer* can't be turned on: this computer can't do it at all.
pub(in crate::tui) fn impossible(screen: &Value) -> bool {
    capability(screen, "computerUse").is_some_and(|c| {
        c["level"] == "unsupported" && ["noDisplay", "noPortal", "systemTooOld"].iter().any(|r| c["reason"] == **r)
    })
}

/// `feature`'s line; `None` before the host said.
pub(in crate::tui) fn line(screen: &Value, feature: &str) -> Option<Line> {
    let plain = |value: &str| Some(Line { value: tr(value).into_owned(), why: None });
    // An older host says only whether bots can act there.
    if screen.is_object() && screen["capabilities"].is_null() && feature == "computerUse" {
        return if screen["computerUse"] == true {
            plain("Ready")
        } else {
            Some(Line { value: tr("Not available").into_owned(), why: Some(tr(SET_UP).into_owned()) })
        };
    }
    let capability = capability(screen, feature)?;
    let unsupported = capability["level"] == "unsupported";
    // Switched off is a choice, not something missing.
    if feature == "remoteScreen" && screen["enabled"] != true && !unsupported {
        return plain("Off");
    }
    if capability["level"] == "full" {
        return plain("Ready");
    }
    let value = tr(if unsupported { "Not available" } else { "Partial" }).into_owned();
    Some(Line { value, why: why(capability, screen["platform"] == "macos") })
}

fn why(capability: &Value, mac: bool) -> Option<String> {
    let text = match capability["reason"].as_str()? {
        "asksAfterRestart" => "Asks for approval again after each restart",
        "noAccessibility" => "Can't type saved logins: accessibility is off",
        "remoteScreenOff" if mac => "Turn on Remote screen on that Mac",
        "needsSetup" | "helperNotRunning" | "remoteScreenOff" => SET_UP,
        "noDisplay" => "This computer has no screen",
        "noPortal" => "This desktop can't share its screen",
        "notOnWindows" => "Not on Windows yet",
        "gstreamerMissing" => {
            let name = capability["detail"].as_str().unwrap_or("GStreamer");
            return Some(tr("Missing package: {name}").replace("{name}", name));
        }
        "systemTooOld" => "This system is too old",
        "driverMissing" | "helperMissing" => "Reinstall Codync on that computer",
        "helperOutdated" => "Update Codync on that computer",
        _ => return None,
    };
    Some(tr(text).into_owned())
}

/// The bot form's few words beside *Use computer*.
pub(super) fn status(screen: &Value, online: bool) -> String {
    if !online {
        return tr("Computer offline").into_owned();
    }
    match line(screen, "computerUse") {
        None => tr("Checking computer access").into_owned(),
        Some(Line { value, why: None }) => value,
        Some(Line { value, why: Some(why) }) => format!("{value}: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn screen(use_: &Value, remote: &Value, enabled: bool) -> Value {
        let mut capabilities = [use_.clone(), remote.clone()];
        capabilities[0]["feature"] = "computerUse".into();
        capabilities[1]["feature"] = "remoteScreen".into();
        json!({"platform": "linux", "enabled": enabled, "capabilities": capabilities})
    }

    #[test]
    fn each_capability_says_how_it_is_and_why_not() {
        let gnome = screen(
            &json!({"level": "partial", "reason": "asksAfterRestart"}),
            &json!({"level": "unsupported", "reason": "gstreamerMissing", "detail": "gstreamer1.0-nice"}),
            true,
        );
        let bots = line(&gnome, "computerUse").expect("a line");
        assert_eq!(
            (bots.value.as_str(), bots.why.as_deref()),
            ("Partial", Some("Asks for approval again after each restart"))
        );
        let viewers = line(&gnome, "remoteScreen").expect("a line");
        assert_eq!(viewers.why.as_deref(), Some("Missing package: gstreamer1.0-nice"));
        let x11 = screen(&json!({"level": "full"}), &json!({"level": "full"}), false);
        assert_eq!(line(&x11, "computerUse").expect("a line").value, "Ready");
        assert_eq!(line(&x11, "remoteScreen").expect("a line").value, "Off");
    }

    #[test]
    fn the_form_says_it_in_a_few_words() {
        let mut mac =
            screen(&json!({"level": "unsupported", "reason": "remoteScreenOff"}), &json!({"level": "full"}), false);
        mac["platform"] = "macos".into();
        assert_eq!(status(&mac, true), "Not available: Turn on Remote screen on that Mac");
        assert_eq!(status(&mac, false), "Computer offline");
        assert_eq!(status(&Value::Null, true), "Checking computer access");
    }

    #[test]
    fn an_older_host_says_whether_bots_can_act_there() {
        assert_eq!(status(&json!({"platform": "macos", "computerUse": true}), true), "Ready");
        let off = json!({"platform": "macos", "computerUse": false});
        assert_eq!(status(&off, true), format!("Not available: {SET_UP}"));
        assert!(line(&off, "remoteScreen").is_none() && !impossible(&off));
    }
}
