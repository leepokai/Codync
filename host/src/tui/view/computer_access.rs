//! Permission status in the bot editor. OS grants happen on the computer's desktop.
use serde_json::Value;

pub(super) fn status(screen: &Value, online: bool) -> &'static str {
    if !online {
        return "Computer offline";
    }
    if screen.is_null() {
        return "Checking computer access";
    }
    if screen["platform"] == "windows" {
        return "Control ready; remote viewing unavailable";
    }
    // Linux X11 and Sway: bots act without Codync Screen, which only the picture needs.
    if screen["computerUse"] == true && !viewing(screen) {
        return "Control ready; remote viewing off";
    }
    if screen["enabled"] != true {
        return "Computer access is off";
    }
    if screen["connected"] != true {
        return "Start Codync Screen";
    }
    if screen["platform"] == "linux" && (screen["capture"] != true || screen["input"] != true) {
        return "Allow screen sharing and control";
    }
    if screen["capture"] != true {
        return "Allow screen recording";
    }
    if screen["input"] != true {
        return "Allow computer control";
    }
    "Computer access ready"
}

/// Bots can use the computer: the host says so (the apps' `controlReady`).
pub(in crate::tui) fn ready(screen: &Value) -> bool {
    screen["computerUse"] == true
}

/// The screen can be watched and taken over: Codync Screen runs with both grants.
fn viewing(screen: &Value) -> bool {
    ["enabled", "connected", "capture", "input"].iter().all(|k| screen[*k] == true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn permission_status_follows_grants_and_revocation() {
        let mut state = json!({"enabled":true,"connected":true,"capture":false,"input":false});
        assert_eq!(status(&state, false), "Computer offline");
        assert_eq!(status(&state, true), "Allow screen recording");
        state["capture"] = true.into();
        assert_eq!(status(&state, true), "Allow computer control");
        state["input"] = true.into();
        assert_eq!(status(&state, true), "Computer access ready");
        state["platform"] = "windows".into();
        assert_eq!(status(&state, true), "Control ready; remote viewing unavailable");
    }

    #[test]
    fn bots_can_use_the_computer_when_the_host_says_so() {
        let state = json!({"enabled":true,"connected":true,"capture":true,"input":true,"computerUse":false});
        assert!(!ready(&state));
        assert!(ready(&json!({"platform":"windows","enabled":false,"computerUse":true})));
        let x11 = json!({"platform":"linux","enabled":false,"computerUse":true});
        assert!(ready(&x11));
        assert_eq!(status(&x11, true), "Control ready; remote viewing off");
    }
}
