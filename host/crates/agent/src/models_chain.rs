//! Which other models of an agent to try on the same login when one model's own limit is used up. Claude Code
//! counts some models against a weekly limit of their own (`seven_day_opus`, …) beside the login's, so Opus can be
//! out while Sonnet still answers. Other agents' limits aren't per model, so they have no chain.

/// A Claude Code model family, from the bot's model (an id or alias). No model, or `default`, is Opus: Claude
/// Code's default. `None` for another agent, or a model this can't place.
pub fn family(backend: &str, model: Option<&str>) -> Option<&'static str> {
    if backend != "claude" {
        return None;
    }
    let model = model.map(str::to_ascii_lowercase).filter(|m| !m.is_empty() && m != "default");
    let Some(model) = model else { return Some("opus") };
    ["fable", "opus", "sonnet", "haiku"].into_iter().find(|f| model.contains(f))
}

/// The models to try next, in order, on the same login once `family`'s own limit is used up: aliases the agent
/// takes as a model id.
pub fn next_models(backend: &str, family: &str) -> &'static [&'static str] {
    match (backend, family) {
        ("claude", "fable") => &["opus", "sonnet"],
        ("claude", "opus") => &["sonnet"],
        _ => &[],
    }
}

/// The usage window (`usage::Window::id`) that is `family`'s own limit, not the login's.
pub fn scoped_window(backend: &str, family: &str) -> Option<&'static str> {
    match (backend, family) {
        ("claude", "opus") => Some("seven_day_opus"),
        ("claude", "sonnet") => Some("seven_day_sonnet"),
        ("claude", "fable") => Some("seven_day_fable"),
        _ => None,
    }
}

/// What the chat calls `family`: "Opus".
pub fn family_name(family: &str) -> &str {
    match family {
        "fable" => "Fable",
        "opus" => "Opus",
        "sonnet" => "Sonnet",
        "haiku" => "Haiku",
        other => other,
    }
}

/// A window this full is used up.
#[cfg(feature = "usage")]
const USED_UP: f64 = 99.5;

/// Whether `family`'s own limit is what's used up in `windows` (the login's last reading): its scoped window is,
/// while no limit of the whole login is (then another model wouldn't answer either).
#[cfg(feature = "usage")]
pub fn model_limited(backend: &str, family: &str, windows: &[crate::usage::Window]) -> bool {
    let Some(own) = scoped_window(backend, family) else { return false };
    let scoped = |id: &str| ["fable", "opus", "sonnet"].iter().any(|f| scoped_window(backend, f) == Some(id));
    let used_up = |w: &&crate::usage::Window| w.text.is_none() && w.percent >= USED_UP;
    windows.iter().filter(used_up).any(|w| w.id == own) && !windows.iter().filter(used_up).any(|w| !scoped(&w.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_models_fall_to_cheaper_ones() {
        assert_eq!(family("claude", None), Some("opus"), "Claude Code's default");
        assert_eq!(family("claude", Some("default")), Some("opus"));
        assert_eq!(family("claude", Some("claude-opus-4-1-20250805")), Some("opus"));
        assert_eq!(family("claude", Some("Sonnet[1m]")), Some("sonnet"));
        assert_eq!(family("claude", Some("fable")), Some("fable"));
        assert_eq!(family("claude", Some("claude-haiku-4-5")), Some("haiku"));
        assert_eq!(family("claude", Some("mystery")), None);
        assert_eq!(family("codex", Some("gpt-5-codex")), None);

        assert_eq!(next_models("claude", "fable"), ["opus", "sonnet"]);
        assert_eq!(next_models("claude", "opus"), ["sonnet"]);
        assert_eq!(next_models("claude", "sonnet"), [] as [&str; 0]);
        assert_eq!(next_models("codex", "opus"), [] as [&str; 0], "codex's limits aren't per model");

        assert_eq!(scoped_window("claude", "opus"), Some("seven_day_opus"));
        assert_eq!(scoped_window("claude", "haiku"), None);
        assert_eq!(family_name("sonnet"), "Sonnet");
    }

    #[cfg(feature = "usage")]
    #[test]
    fn only_a_models_own_limit_is_the_models() {
        use crate::usage::Window;
        let reading = |five_hour: f64, weekly: f64, opus: f64| {
            vec![
                Window::new("five_hour", "5-hour", five_hour, Some(1_000)),
                Window::new("seven_day", "Weekly", weekly, Some(2_000)),
                Window::new("seven_day_opus", "Weekly · Opus", opus, Some(3_000)),
                Window::new("seven_day_sonnet", "Weekly · Sonnet", 40.0, Some(3_000)),
                Window::note("extra", "Extra usage", "$4.20"),
            ]
        };
        assert!(model_limited("claude", "opus", &reading(30.0, 80.0, 100.0)));
        assert!(model_limited("claude", "opus", &reading(30.0, 80.0, 99.5)));
        assert!(!model_limited("claude", "opus", &reading(30.0, 80.0, 99.0)), "not used up yet");
        assert!(!model_limited("claude", "opus", &reading(100.0, 80.0, 100.0)), "the login's 5-hour limit is too");
        assert!(!model_limited("claude", "opus", &reading(30.0, 100.0, 100.0)), "the login's weekly limit is too");
        assert!(!model_limited("claude", "sonnet", &reading(30.0, 80.0, 100.0)), "Opus's limit isn't Sonnet's");
        assert!(!model_limited("claude", "haiku", &reading(30.0, 80.0, 100.0)), "no limit of its own");
        let mut fable = reading(30.0, 80.0, 100.0);
        fable.push(Window::new("seven_day_fable", "Weekly · Fable", 100.0, None));
        assert!(model_limited("claude", "fable", &fable), "another model's used-up limit isn't the login's");
        assert!(!model_limited("codex", "opus", &reading(30.0, 80.0, 100.0)));
    }
}
