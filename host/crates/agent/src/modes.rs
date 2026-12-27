//! The agent's session modes: how it asks before it acts (Claude's Manual / Accept edits / Plan / Auto, Codex's
//! Read-only / Auto review / Full access…), as its `mode` config option or the older `modes` field lists them.
//! A bot names the one it wants (`BotConfig::mode`), kept as is on every agent: one that lacks it runs the bot in its
//! [`Modes::stand_in`], never freer than the mode the user picked. Codync's own [`ASK`] and [`APPROVE`] carry over to
//! every agent ([`carries_over`]): the agent works in the mode its session opened in, and they say what is done with
//! what it asks; [`asks_nothing`] tells the modes that never ask.

use crate::acp::text;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The mode where the agent itself decides what is safe and asks only about the rest. Codync's name for it, and
/// Claude's id: an agent that calls it something else (Codex's `agent`, "Auto review") is listed under it.
pub const AUTO: &str = "auto";

/// Claude's id for the mode that never asks (its `--dangerously-skip-permissions`).
pub const BYPASS: &str = "bypassPermissions";

/// Codync's own, on any agent: it works in the mode its session opened in, and what it asks about waits for the user.
pub const ASK: &str = "ask";

/// Codync's own, on any agent: it works in the mode its session opened in, and what it asks about is approved. Ranked
/// with bypass and full access ([`asks_nothing`]). Not `approve`: that is Goose's mode that asks before every tool.
pub const APPROVE: &str = "approveAll";

/// Codex's mode (Codync's adapter) for a thread its own config opened in no preset: only that session lists it, and
/// clients aren't offered it ([`Modes::catalog`]), since Ask me ([`ASK`]) already means the mode a session opened in.
pub const CODEX_CUSTOM: &str = "custom";

/// One mode, with the agent's own id and words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

/// A session's modes as the agent last listed them; kept for the next host when the agent outlives this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modes {
    /// The config option that switches them; none for an agent that lists only the older `modes` field.
    pub config_id: Option<String>,
    pub current: Option<String>,
    /// The mode the session opened in, which a bot without a mode of its own works in.
    pub opening: Option<String>,
    /// In the agent's order.
    pub list: Vec<Mode>,
    /// The id of its Auto mode, if it has one.
    auto: Option<String>,
    /// The mode a turn under a ceiling took the session out of, until the bot's own turn puts it back: where a bot
    /// that wants [`AUTO`] works on an agent without one, which no other field names.
    pub lowered_from: Option<String>,
}

/// How freely a turn may work at most, whatever the bot's mode (in Codync, what the network's rules allow the sender
/// of the text it works on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ceiling {
    /// The agent's read-only or plan mode: it changes nothing without asking.
    ReadOnly,
    /// The agent asks before every change and command (a read-only mode where it has no such mode: there it asks
    /// to go further).
    Ask,
    /// The agent's Auto mode at most: it does by itself what it judges safe.
    Auto,
}

/// What a session does for the mode a bot wants (see [`switch`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Switch<'a> {
    /// It's in that mode already, or the bot wants [`AUTO`] from an agent without one, which keeps its own (one no
    /// freer than Auto).
    Stay,
    To(&'a Mode),
    /// The agent doesn't have that mode: it runs the bot in this one, its [`Modes::stand_in`] (maybe the one it's in).
    StandIn(&'a Mode),
    /// The agent doesn't have that mode nor any to stand in for it: the turn doesn't start, rather than run more
    /// freely than the user picked.
    Missing,
}

impl Modes {
    /// From a `session/new` / `session/load` answer or a `config_option_update` of agent `backend`; none when the
    /// agent lists no modes.
    pub fn from_session(session: &Value, backend: &str) -> Option<Self> {
        let (config_id, current, list) = if let Some(option) =
            session["configOptions"].as_array().into_iter().flatten().find(|o| o["category"] == "mode")
        {
            let mut list = Vec::new();
            flatten(&option["options"], &mut list);
            (text(&option["id"]), text(&option["currentValue"]), list)
        } else {
            let modes = &session["modes"];
            let list: Vec<Mode> =
                modes["availableModes"].as_array().into_iter().flatten().filter_map(|m| entry(&m["id"], m)).collect();
            if mirrors_thinking(session, &list) {
                return None;
            }
            (None, text(&modes["currentModeId"]), list)
        };
        let auto = auto_mode(backend, &list).map(|m| m.id.clone());
        (!list.is_empty()).then(|| Self {
            config_id,
            opening: current.clone(),
            current,
            list,
            auto,
            lowered_from: None,
        })
    }

    fn by_id(&self, id: &str) -> Option<&Mode> {
        self.list.iter().find(|m| m.id == id)
    }

    /// The mode this agent runs a bot in when it doesn't have `wanted`, the bot's mode (another agent's id): the most
    /// permissive of its modes that is no more permissive than `wanted` (see [`rank`]; the same rank qualifies, so
    /// Claude's `bypassPermissions` runs as Codex's Full access), the first listed on a tie. `None` when none
    /// qualifies, so the agent doesn't take the turn rather than work more freely than the user picked; also when
    /// `wanted` itself can't be ranked (OpenCode's `build`), since how free it is can't be told.
    pub fn stand_in(&self, wanted: &str) -> Option<&Mode> {
        self.freest_within(if wanted == AUTO { AUTO_RANK } else { rank(wanted)? })
    }

    /// The most permissive mode ranked `limit` or lower, the first listed on a tie.
    fn freest_within(&self, limit: u8) -> Option<&Mode> {
        let mut best: Option<(u8, &Mode)> = None;
        for mode in &self.list {
            let r = self.rank_of(mode);
            if r < UNKNOWN && r <= limit && best.is_none_or(|(b, _)| r > b) {
                best = Some((r, mode));
            }
        }
        best.map(|(_, mode)| mode)
    }

    /// The mode a bot that wants `wanted` works in here: the agent's own id, [`AUTO`] for its Auto mode under any id
    /// (without one, see [`Self::without_auto`]), the mode the session opened in for `None` or for [`ASK`] /
    /// [`APPROVE`] where the agent has no mode by that id.
    fn own(&self, wanted: Option<&str>) -> Option<&Mode> {
        let id = match wanted {
            Some(AUTO) => return self.auto.as_deref().and_then(|id| self.by_id(id)).or_else(|| self.without_auto()),
            Some(id) if !carries_over(id) || self.by_id(id).is_some() => Some(id),
            _ => self.opening.as_deref(),
        };
        id.and_then(|id| self.by_id(id))
    }

    /// Where a bot that wants [`AUTO`] works on an agent without one: the mode a ceiling turn took the session out of,
    /// else the one it's in; but not one ranked freer than Auto (Gemini's YOLO), which gives way to the agent's
    /// freest mode that isn't (its Auto Edit), where it has one.
    fn without_auto(&self) -> Option<&Mode> {
        let kept = self.lowered_from.as_deref().or(self.current.as_deref()).and_then(|id| self.by_id(id))?;
        let freer = (AUTO_RANK + 1..UNKNOWN).contains(&self.rank_of(kept));
        Some(if freer { self.freest_within(AUTO_RANK).unwrap_or(kept) } else { kept })
    }

    /// The mode a turn under `ceiling` runs in for a bot that wants `wanted`: the bot's own when it is no freer than
    /// the ceiling, otherwise the freest that is no freer than either, so a ceiling never lets the bot work more
    /// freely than it is set to. `None` when the agent has none (or `wanted` is a mode it lacks that can't be
    /// ranked), so the turn doesn't start rather than work more freely than that.
    pub fn under(&self, wanted: Option<&str>, ceiling: Ceiling) -> Option<&Mode> {
        let ceiling = match ceiling {
            Ceiling::ReadOnly => READ_ONLY_RANK,
            Ceiling::Ask => ASK_RANK,
            Ceiling::Auto => AUTO_RANK,
        };
        let own = self.own(wanted);
        let limit = match (own, wanted) {
            (Some(mode), _) => self.rank_of(mode),
            // A mode the agent lacks (another agent's), as its stand-in ranks it.
            (None, Some(id)) if id != AUTO => rank(id)?,
            (None, _) => UNKNOWN,
        }
        .min(ceiling);
        own.filter(|m| self.rank_of(m) <= limit).or_else(|| self.freest_within(limit))
    }

    /// The mode an agent is held read only in, whatever the bot's: its read-only mode, else its asking mode. `None`
    /// when it has neither, so nothing in the session holds it.
    pub fn careful(&self) -> Option<&Mode> {
        self.under(None, Ceiling::ReadOnly).or_else(|| self.under(None, Ceiling::Ask))
    }

    /// How freely `mode` lets this agent act: its Auto mode ranks as Auto; any other the higher of what its id and
    /// name say, [`UNKNOWN`] when neither says.
    fn rank_of(&self, mode: &Mode) -> u8 {
        if self.auto.as_deref() == Some(mode.id.as_str()) {
            return AUTO_RANK;
        }
        rank(&mode.id).into_iter().chain(rank(&mode.name)).max().unwrap_or(UNKNOWN)
    }

    /// Mode `id`, where it is freer than the one the session is in: how freely a session may work that was asked to
    /// switch to it and never answered.
    pub fn freer_than_current(&self, id: &str) -> Option<Mode> {
        let (mode, current) = (self.by_id(id)?, self.by_id(self.current.as_deref()?)?);
        (self.rank_of(mode) > self.rank_of(current)).then(|| self.named(mode))
    }

    /// The mode the session is in, by its catalog id; one the catalog doesn't offer too, by the agent's own.
    pub fn current_mode(&self) -> Option<Mode> {
        Some(self.named(self.by_id(self.current.as_deref()?)?))
    }

    fn named(&self, mode: &Mode) -> Mode {
        Mode { id: self.catalog_id(mode), ..mode.clone() }
    }

    /// The session's reported selection under the same id as the client's menu, including Auto.
    pub fn current_catalog_id(&self) -> Option<String> {
        let mode = self.by_id(self.current.as_deref()?)?;
        (mode.id != CODEX_CUSTOM && (mode.id != AUTO || self.auto.as_deref() == Some(AUTO)))
            .then(|| self.catalog_id(mode))
    }

    /// The id clients list `mode` under: [`AUTO`] for the agent's Auto mode, its own id otherwise.
    fn catalog_id(&self, mode: &Mode) -> String {
        if self.auto.as_deref() == Some(mode.id.as_str()) { AUTO.to_owned() } else { mode.id.clone() }
    }

    /// The id a bot's stored mode `wanted` (another agent's) becomes once this agent runs it as `mode`, so clients list
    /// the mode in effect: the id `mode` has in the [`Self::catalog`]. `None` when `mode` is more restrictive than
    /// `wanted`: the user's pick is kept, not lowered.
    pub fn kept_id(&self, wanted: &str, mode: &Mode) -> Option<String> {
        let wanted = rank(wanted)?;
        (self.rank_of(mode) == wanted).then(|| self.catalog_id(mode))
    }

    /// What clients offer: `[{id, name, description}]`, the Auto mode first and listed as [`AUTO`], so a bot's choice
    /// carries over to another agent that has one.
    pub fn catalog(&self) -> Value {
        let auto = self.auto.as_deref();
        let mut modes: Vec<Mode> = self.list.clone();
        // Another agent's mode under Codync's id for Auto (Goose's approves every tool call) can't be told apart from
        // it, so it isn't offered.
        modes.retain(|m| m.id != AUTO || auto == Some(AUTO));
        // Not every session of the agent has it, so a bot set to it would find it missing on the next.
        modes.retain(|m| m.id != CODEX_CUSTOM);
        modes.sort_by_key(|m| Some(m.id.as_str()) != auto);
        for mode in &mut modes {
            mode.id = self.catalog_id(mode);
        }
        json!(modes)
    }
}

/// Whether Codync itself approves what the agent asks for a bot in `mode`: only Codync's own [`APPROVE`], for an agent
/// without modes. An agent's own mode that never asks (Antigravity's Turbo) is the agent's launch flag, never Codync
/// answering for it.
pub fn approves_requests(mode: Option<&str>) -> bool {
    mode == Some(APPROVE)
}

/// The agents whose running turn was seen to work in the mode its session is switched to
/// (docs/features/mode-switch.md#agents; the `mode-switch` check runs each).
const TAKE_MODE_MID_TURN: [&str; 9] =
    ["claude", "codex", "copilot", "gemini", "qwen", "kimi", "opencode", "omp", "antigravity"];

/// Whether a switch of session mode reaches the turn agent `backend` runs, rather than only its next one. An agent may
/// answer the switch and keep the running turn as it began (Kilo, Cline), so one nobody checked, a custom command too,
/// counts as such. Codex takes some, and refuses the rest as [`crate::acp::takes_mode_next_turn`] says.
pub fn reaches_running_turn(backend: &str) -> bool {
    TAKE_MODE_MID_TURN.contains(&backend)
}

/// The option to set again, to the value it has, for a session that already ran to work in the mode it was switched to:
/// its id and value, from the `answer` to the switch. Cline builds a session with its mode at the first prompt and
/// answers later switches without using them (cline#13040); its provider, picked again, has the next prompt build the
/// session anew with all that was said.
pub fn rebuilds_session<'a>(backend: &str, answer: &'a Value) -> Option<(&'static str, &'a str)> {
    let options = answer["configOptions"].as_array().filter(|_| backend == "cline")?;
    let provider = options.iter().find(|o| o["id"] == "provider")?;
    Some(("provider", provider["currentValue"].as_str()?))
}

/// What a session in `modes` (none: the agent lists none) does for a bot that wants `wanted`: the agent's own id, or
/// [`AUTO`] for its Auto mode under any id; `None`, [`ASK`] and [`APPROVE`] for the mode the session opened in. Any
/// other agent's id runs in this agent's stand-in for it; on an agent without modes, only one that asks nothing
/// ([`asks_nothing`]) runs, in the mode the session opened in.
pub fn switch<'a>(modes: Option<&'a Modes>, wanted: Option<&str>) -> Switch<'a> {
    let lacked = wanted.filter(|id| !carries_over(id));
    let Some(modes) = modes else {
        // An agent without modes works in the one its session opened in, and what it asks comes to the user: never
        // freer than a mode that asks nothing, so it may run a bot in one (Pi taking over from Claude's Bypass).
        return if lacked.is_some_and(|id| !asks_nothing(Some(id))) { Switch::Missing } else { Switch::Stay };
    };
    match (modes.own(wanted), lacked) {
        (Some(mode), _) if modes.current.as_deref() != Some(&mode.id) => Switch::To(mode),
        (Some(_), _) | (None, None) => Switch::Stay,
        (None, Some(id)) => modes.stand_in(id).map_or(Switch::Missing, Switch::StandIn),
    }
}

/// The mode a bot that wants `wanted` works in on agent `backend`, whose modes clients were offered as `catalog`
/// ([`Modes::catalog`], none while unread): `wanted` where the agent has it or it carries over, else the agent's
/// [`Modes::stand_in`] for it, by its catalog id, so clients show the mode in effect. `wanted` as it is when the agent
/// has none to stand in, since its turns don't start then. Antigravity's Turbo as it is: a launch flag the shared
/// catalog never lists ([`crate::turbo`]), not a mode it lacks.
pub fn in_effect(catalog: &Value, backend: &str, wanted: Option<&str>) -> Option<String> {
    if crate::turbo::is_mode(backend, wanted) {
        return wanted.map(str::to_owned);
    }
    let modes = Modes::from_session(&json!({"modes": {"availableModes": catalog}}), backend);
    match (modes.as_ref(), switch(modes.as_ref(), wanted)) {
        (Some(modes), Switch::StandIn(mode)) => Some(modes.catalog_id(mode)),
        _ => wanted.map(str::to_owned),
    }
}

/// The rank of a read-only or plan mode (see [`rank`]).
const READ_ONLY_RANK: u8 = 0;
/// The rank of a mode that asks before every edit and command (see [`rank`]).
const ASK_RANK: u8 = 1;
/// The rank of an Auto mode (see [`rank`]).
const AUTO_RANK: u8 = 3;
/// The rank of a mode that never asks: bypass, full access, YOLO, [`APPROVE`] (see [`rank`]).
const FREE_RANK: u8 = 4;
/// A mode [`rank`] can't place: the most permissive, so it never stands in for another.
const UNKNOWN: u8 = 5;

/// How freely a mode lets the agent act, from its id or name, least first: read-only and plan (0), ask, manual and
/// `default` (Claude's Manual) (1), auto-edit and Codex's `workspace` (its Default: edits the workspace unasked) (2),
/// Auto ([`AUTO_RANK`], only the agent's own: another agent's `auto` may approve everything), bypass,
/// full access and [`APPROVE`] ([`FREE_RANK`]). `None` for words it doesn't know.
fn rank(word: &str) -> Option<u8> {
    let word: String = word.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match word.as_str() {
        "readonly" | "plan" => Some(READ_ONLY_RANK),
        // `default` is Claude's Manual (and Gemini's ask-first default): it asks before every edit.
        "ask" | "manual" | "dontask" | "default" => Some(ASK_RANK),
        "autoedit" | "acceptedits" | "workspace" => Some(2),
        "bypass" | "bypasspermissions" | "fullaccess" | "agentfullaccess" | "yolo" | "approveall" => Some(FREE_RANK),
        _ => None,
    }
}

/// Whether `mode` (an agent's id or name) is read-only or plan: one that changes nothing without asking.
pub fn read_only(mode: &str) -> bool {
    rank(mode) == Some(READ_ONLY_RANK)
}

/// Whether `id` is one of Codync's own modes, which every agent runs a bot in ([`AUTO`], [`ASK`], [`APPROVE`]), so a
/// bot's choice of it carries over to another agent.
pub fn carries_over(id: &str) -> bool {
    matches!(id, AUTO | ASK | APPROVE)
}

/// Whether a bot in `mode` (its id, as `BotConfig::mode` names it) works without being asked anything: Claude's
/// Bypass permissions, Codex's Full access, Gemini's YOLO, or [`APPROVE`]. Every other
/// mode, Auto and the auto-edit ones included, and none, may still ask.
pub fn asks_nothing(mode: Option<&str>) -> bool {
    mode.and_then(rank) == Some(FREE_RANK)
}

/// The agent's Auto mode: Claude's or Antigravity's `auto` (which approves workspace edits and what its sandbox
/// contains, and judges the rest), or one named "Auto review" (Codex's `agent`). Only these: another agent's `auto` may
/// approve everything without asking (Goose's).
fn auto_mode<'a>(backend: &str, list: &'a [Mode]) -> Option<&'a Mode> {
    list.iter()
        .find(|m| matches!(backend, "claude" | "antigravity") && m.id == AUTO)
        .or_else(|| list.iter().find(|m| m.name.eq_ignore_ascii_case("auto review")))
}

/// Whether the older `modes` field only repeats the session's reasoning option (category `thought_level`), as pi-acp
/// lists pi's thinking levels there (#1312): how hard the model thinks, not how the agent asks, so no modes at all.
fn mirrors_thinking(session: &Value, list: &[Mode]) -> bool {
    let thinking =
        session["configOptions"].as_array().into_iter().flatten().filter(|o| o["category"] == "thought_level");
    let mut levels = Vec::new();
    for option in thinking {
        flatten(&option["options"], &mut levels);
    }
    !list.is_empty() && list.iter().all(|m| levels.iter().any(|level| level.id == m.id))
}

fn flatten(options: &Value, out: &mut Vec<Mode>) {
    for option in options.as_array().into_iter().flatten() {
        if option["options"].is_array() {
            flatten(&option["options"], out);
        } else if let Some(mode) = entry(&option["value"], option)
            && !out.iter().any(|m| m.id == mode.id)
        {
            out.push(mode);
        }
    }
}

fn entry(id: &Value, mode: &Value) -> Option<Mode> {
    let id = text(id)?;
    let description = text(&mode["description"]).map(sentence);
    Some(Mode { name: text(&mode["name"]).unwrap_or_else(|| id.clone()), description, id })
}

/// Clients put Codync's own sentence after the agent's description, so it ends like one ("Claude handles
/// permission decisions" has no period).
fn sentence(mut s: String) -> String {
    if !s.ends_with(['.', '!', '?', '。', '！', '？']) {
        s.push('.');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude() -> Value {
        json!({"configOptions": [
            {"id": "model", "category": "model", "type": "select", "options": []},
            {"id": "mode", "category": "mode", "type": "select", "currentValue": "default", "options": [
                {"value": "default", "name": "Manual", "description": "Always ask before making changes"},
                {"value": "acceptEdits", "name": "Accept edits"},
                {"value": "plan", "name": "Plan"},
                {"value": "auto", "name": "Auto", "description": "Claude handles permission decisions"}]}]})
    }

    fn codex() -> Value {
        json!({"configOptions": [{"id": "mode", "category": "mode", "type": "select", "currentValue": "agent", "options": [
            {"value": "read-only", "name": "Read-only"},
            {"value": "workspace", "name": "Default"},
            {"value": "agent", "name": "Auto review", "description": "Only ask for actions detected as potentially unsafe"},
            {"value": "agent-full-access", "name": "Full access"}]}]})
    }

    fn goose() -> Value {
        json!({"modes": {"currentModeId": "smart_approve", "availableModes": [
            {"id": "auto", "name": "auto", "description": "Automatically approve tool calls"},
            {"id": "approve", "name": "approve"}, {"id": "smart_approve", "name": "smart_approve"},
            {"id": "chat", "name": "chat"}]}})
    }

    fn antigravity() -> Value {
        json!({"modes": {"currentModeId": "default", "availableModes": [
            {"id": "default", "name": "Default"}, {"id": "accept-edits", "name": "Accept edits"},
            {"id": "plan", "name": "Plan"}, {"id": "auto", "name": "Auto"}]}})
    }

    fn to(modes: &Modes, wanted: Option<&str>) -> Option<String> {
        match switch(Some(modes), wanted) {
            Switch::To(mode) => Some(mode.id.clone()),
            Switch::StandIn(mode) => Some(format!("as {}", mode.id)),
            Switch::Stay => None,
            Switch::Missing => Some("missing".into()),
        }
    }

    #[test]
    fn auto_is_the_agents_own_auto_mode_under_any_id() {
        let claude = Modes::from_session(&claude(), "claude").unwrap();
        assert_eq!(claude.config_id.as_deref(), Some("mode"));
        assert_eq!(to(&claude, Some(AUTO)).as_deref(), Some("auto"));
        assert_eq!(to(&claude, Some("plan")).as_deref(), Some("plan"));
        assert_eq!(to(&claude, Some("default")), None, "already in it");
        let codex = Modes::from_session(&codex(), "codex").unwrap();
        assert_eq!(to(&codex, Some(AUTO)), None, "its Auto review is where it starts");
        assert_eq!(to(&codex, Some("read-only")).as_deref(), Some("read-only"));
        let manual = json!({"modes": {"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]}});
        let legacy = Modes::from_session(&manual, "kimi").unwrap();
        assert_eq!((legacy.config_id.as_deref(), legacy.current.as_deref()), (None, Some("ask")));
        assert_eq!(to(&legacy, Some(AUTO)), None, "no Auto mode: it keeps its own, and the bot asks the user");
        assert!(Modes::from_session(&json!({"configOptions": [{"id": "model", "category": "model"}]}), "x").is_none());
    }

    #[test]
    fn antigravity_lists_only_its_own_modes_and_codync_never_approves_for_it() {
        let agy = Modes::from_session(&antigravity(), "antigravity").unwrap();
        let ids =
            |m: &Modes| -> Vec<Value> { m.catalog().as_array().unwrap().iter().map(|m| m["id"].clone()).collect() };
        // No host-made Bypass: its full access is the official launch flag (Turbo), added per bot by the host.
        assert_eq!(ids(&agy), [json!("auto"), json!("default"), json!("accept-edits"), json!("plan")]);
        assert_eq!(to(&agy, Some(AUTO)).as_deref(), Some("auto"));
        // A mode that never asks, which its session lacks, stands in as its Auto: never freer, and what Auto asks
        // goes to the user.
        assert_eq!(to(&agy, Some(BYPASS)).as_deref(), Some("as auto"));
        assert_eq!(to(&agy, Some("agent-full-access")).as_deref(), Some("as auto"));
        assert!(!approves_requests(Some(BYPASS)), "Codync never answers allow in an agent's own mode");
        assert!(approves_requests(Some(APPROVE)));
        // A stand-in is never stored in place of the pick: Auto is lower than full access.
        let kept = |wanted: &str| agy.stand_in(wanted).and_then(|mode| agy.kept_id(wanted, mode));
        assert_eq!(kept("agent-full-access"), None);
        assert_eq!(kept(BYPASS), None);
        assert_eq!(kept("autoedit").as_deref(), Some("accept-edits"));
        let old =
            json!({"modes": {"currentModeId": "default", "availableModes": [{"id": "default", "name": "Default"}]}});
        let old = Modes::from_session(&old, "antigravity").unwrap();
        let lower = old.stand_in("autoedit").expect("Default stands in");
        assert_eq!(old.kept_id("autoedit", lower), None, "a lower stand-in never replaces the pick");
        assert_eq!(kept("read-only").as_deref(), Some("plan"), "an equal rank is stored under its catalog id");
        // A ceiling still lowers full access to what it allows.
        assert_eq!(agy.under(Some(BYPASS), Ceiling::Ask).map(|m| m.id.as_str()), Some("default"));
        // A thread in Turbo shows as Turbo, not as the Auto its shared list would stand in.
        assert_eq!(in_effect(&agy.catalog(), "antigravity", Some(BYPASS)).as_deref(), Some(BYPASS));
    }

    #[test]
    fn codexs_custom_mode_is_never_offered_to_clients() {
        let mut custom = codex();
        custom["configOptions"][0]["currentValue"] = CODEX_CUSTOM.into();
        let options = custom["configOptions"][0]["options"].as_array_mut().expect("options");
        options.push(json!({"value": CODEX_CUSTOM, "name": "Custom"}));
        let modes = Modes::from_session(&custom, "codex").expect("modes");
        assert!(modes.catalog().as_array().expect("a list").iter().all(|m| m["id"] != CODEX_CUSTOM));
        assert_eq!(switch(Some(&modes), Some(ASK)), Switch::Stay, "Ask me is the mode it opened in");
    }

    #[test]
    fn the_mode_in_effect_is_the_wanted_one_or_the_agents_stand_in_by_its_catalog_id() {
        let codex = Modes::from_session(&codex(), "codex").unwrap().catalog();
        assert_eq!(in_effect(&codex, "codex", Some("bypassPermissions")).as_deref(), Some("agent-full-access"));
        assert_eq!(in_effect(&codex, "codex", Some("plan")).as_deref(), Some("read-only"));
        assert_eq!(in_effect(&codex, "codex", Some(AUTO)).as_deref(), Some(AUTO), "Auto carries over");
        assert_eq!(in_effect(&codex, "codex", Some("read-only")).as_deref(), Some("read-only"), "its own");
        assert_eq!(in_effect(&codex, "codex", None), None, "the agent's default");
        let claude = Modes::from_session(&claude(), "claude").unwrap().catalog();
        assert_eq!(in_effect(&claude, "claude", Some("agent-full-access")).as_deref(), Some(AUTO));
        assert_eq!(in_effect(&claude, "claude", Some("build")).as_deref(), Some("build"), "none stands in");
        assert_eq!(in_effect(&Value::Null, "codex", Some("plan")).as_deref(), Some("plan"), "no list read yet");
    }

    /// pi-acp 0.0.36's `session/new` answer: pi's thinking levels as a `thought_level` option, repeated as `modes`.
    fn pi() -> Value {
        let levels = crate::pi::THINKING_LEVELS;
        let modes: Vec<Value> =
            levels.iter().map(|l| json!({"id": l, "name": format!("Thinking: {l}"), "description": null})).collect();
        let options: Vec<Value> =
            levels.iter().map(|l| json!({"value": l, "name": format!("Thinking: {l}"), "description": null})).collect();
        json!({
            "configOptions": [
                {"type": "select", "id": "model", "category": "model", "currentValue": "m", "options": [{"value": "m"}]},
                {"type": "select", "id": "thought_level", "category": "thought_level", "currentValue": "medium", "options": options},
            ],
            "modes": {"currentModeId": "medium", "availableModes": modes},
        })
    }

    #[test]
    fn pis_thinking_levels_are_not_its_modes() {
        assert_eq!(Modes::from_session(&pi(), "pi"), None, "so clients offer Ask me and Approve automatically");
        // A full-access bot Pi takes over from Claude Code still gets its turn.
        assert_eq!(switch(Modes::from_session(&pi(), "pi").as_ref(), Some(BYPASS)), Switch::Stay);
        // Modes of their own beside a reasoning option stay modes.
        let mut own = pi();
        own["modes"] = json!({"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]});
        assert_eq!(Modes::from_session(&own, "pi").map(|m| m.list.len()), Some(2));
    }

    #[test]
    fn a_session_that_never_answered_a_switch_may_work_in_the_freer_mode() {
        let codex = Modes::from_session(&codex(), "codex").unwrap();
        assert_eq!(codex.freer_than_current("agent-full-access").map(|m| m.id).as_deref(), Some("agent-full-access"));
        assert_eq!(codex.freer_than_current("read-only"), None, "its current one is the freer");
        assert_eq!(codex.freer_than_current("gone"), None);
    }

    #[test]
    fn a_mode_the_agent_lacks_runs_in_its_stand_in_never_a_freer_one() {
        let codex = Modes::from_session(&codex(), "codex").unwrap();
        assert_eq!(to(&codex, Some("plan")).as_deref(), Some("as read-only"), "Plan never becomes Auto review");
        assert_eq!(to(&codex, Some("default")).as_deref(), Some("as read-only"), "nor Claude's Manual");
        assert_eq!(to(&codex, Some("bypassPermissions")).as_deref(), Some("as agent-full-access"), "the same level");
        assert_eq!(to(&codex, Some("build")).as_deref(), Some("missing"), "how free it is can't be told");
        let on_claude = Modes::from_session(&claude(), "claude").unwrap();
        assert_eq!(to(&on_claude, Some("read-only")).as_deref(), Some("as plan"));
        assert_eq!(to(&on_claude, Some("agent-full-access")).as_deref(), Some("as auto"), "no bypass listed");
        // Already in its stand-in: it stays there, still as the stand-in.
        let manual = json!({"modes": {"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]}});
        let legacy = Modes::from_session(&manual, "kimi").unwrap();
        assert_eq!(to(&legacy, Some("default")).as_deref(), Some("as ask"));
        assert_eq!(to(&legacy, Some("plan")).as_deref(), Some("missing"), "nothing as careful as Plan");
        assert_eq!(switch(None, Some("plan")), Switch::Missing, "an agent without modes");
        assert_eq!(switch(None, Some(BYPASS)), Switch::Stay, "what it asks still comes to the user");
        assert_eq!(switch(None, Some("agent-full-access")), Switch::Stay);
        assert_eq!(switch(None, Some("acceptEdits")), Switch::Missing, "it may do more than edits unasked");
        assert_eq!(switch(None, Some(AUTO)), Switch::Stay);
        assert_eq!(switch(None, None), Switch::Stay);
        assert_eq!((switch(None, Some(ASK)), switch(None, Some(APPROVE))), (Switch::Stay, Switch::Stay), "its own");
        // Goose's `auto` approves every tool call: it isn't the Auto mode, nor offered under its id.
        let goose = Modes::from_session(&goose(), "goose").unwrap();
        assert_eq!(to(&goose, Some(AUTO)), None);
        let ids: Vec<Value> = goose.catalog().as_array().unwrap().iter().map(|m| m["id"].clone()).collect();
        assert_eq!(ids, [json!("approve"), json!("smart_approve"), json!("chat")]);
        // Nor is Claude's, run as a custom command: Codync can't tell which agent it is.
        let custom = Modes::from_session(&claude(), "custom").unwrap();
        assert_eq!(to(&custom, Some(AUTO)), None);
    }

    #[test]
    fn an_agent_stands_in_with_its_freest_mode_no_freer_than_the_bots() {
        let stand_in = |modes: &Modes, wanted: &str| modes.stand_in(wanted).map(|m| m.id.clone());
        let codex = Modes::from_session(&codex(), "codex").unwrap();
        assert_eq!(stand_in(&codex, "plan").as_deref(), Some("read-only"));
        assert_eq!(stand_in(&codex, "acceptEdits").as_deref(), Some("workspace"), "Auto review is freer");
        assert_eq!(stand_in(&codex, "default").as_deref(), Some("read-only"), "its Default edits unasked");
        assert_eq!(stand_in(&codex, "bypassPermissions").as_deref(), Some("agent-full-access"));
        let claude = Modes::from_session(&claude(), "claude").unwrap();
        assert_eq!(stand_in(&claude, "read-only").as_deref(), Some("plan"));
        assert_eq!(stand_in(&claude, "agent-full-access").as_deref(), Some("auto"));
        assert_eq!(stand_in(&codex, AUTO).as_deref(), Some("agent"), "the bot's Auto takes the step's Auto review");
        // A bot mode that can't be ranked never lets a fallback pick one, not even full access.
        assert_eq!(stand_in(&codex, "build"), None);
        // Claude's Manual is `default`: a fallback never takes an edit-without-asking mode for it.
        let edits = json!({"modes": {"currentModeId": "acceptEdits", "availableModes": [{"id": "plan", "name": "Plan"}, {"id": "acceptEdits", "name": "Accept edits"}]}});
        let edits = Modes::from_session(&edits, "other").unwrap();
        assert_eq!(stand_in(&edits, "default").as_deref(), Some("plan"));
        // Nothing as careful as Plan: no stand-in, and never the mode it opened in for that alone.
        let manual = json!({"modes": {"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]}});
        let legacy = Modes::from_session(&manual, "kimi").unwrap();
        assert_eq!(stand_in(&legacy, "plan"), None);
        assert_eq!(stand_in(&legacy, "default").as_deref(), Some("ask"), "Code is unknown, so never picked");
        // Goose's `auto` approves every tool call: unknown, like its other modes, so nothing stands in.
        let goose = Modes::from_session(&goose(), "goose").unwrap();
        assert_eq!(stand_in(&goose, "bypassPermissions"), None);
    }

    #[test]
    fn a_ceiling_keeps_the_bots_mode_when_careful_enough_and_lowers_it_otherwise() {
        let under = |modes: &Modes, wanted: Option<&str>, ceiling| modes.under(wanted, ceiling).map(|m| m.id.clone());
        let claude = Modes::from_session(&claude(), "claude").unwrap();
        assert_eq!(under(&claude, Some("bypassPermissions"), Ceiling::Ask).as_deref(), Some("default"));
        assert_eq!(under(&claude, Some(AUTO), Ceiling::Ask).as_deref(), Some("default"));
        assert_eq!(under(&claude, Some("acceptEdits"), Ceiling::Ask).as_deref(), Some("default"));
        assert_eq!(under(&claude, Some("plan"), Ceiling::Ask).as_deref(), Some("plan"), "never freer than the bot");
        assert_eq!(under(&claude, None, Ceiling::Ask).as_deref(), Some("default"), "the mode it opened in");
        assert_eq!(under(&claude, Some("acceptEdits"), Ceiling::Auto).as_deref(), Some("acceptEdits"));
        assert_eq!(under(&claude, Some(AUTO), Ceiling::Auto).as_deref(), Some("auto"));
        // Codex has no mode that asks each time: read-only, where it asks to go further.
        let codex = Modes::from_session(&codex(), "codex").unwrap();
        assert_eq!(under(&codex, Some("agent-full-access"), Ceiling::Ask).as_deref(), Some("read-only"));
        assert_eq!(under(&codex, Some("agent-full-access"), Ceiling::Auto).as_deref(), Some("agent"));
        assert_eq!(under(&codex, None, Ceiling::Auto).as_deref(), Some("agent"));
        // A plan thread: only the agent's read-only or plan mode, whatever the bot wants.
        assert_eq!(under(&claude, Some(AUTO), Ceiling::ReadOnly).as_deref(), Some("plan"));
        assert_eq!(under(&codex, Some("agent"), Ceiling::ReadOnly).as_deref(), Some("read-only"));
        assert!(read_only("plan") && read_only("Read-only") && !read_only("default"));
        // Modes that can't be ranked may approve everything: none fits under a ceiling.
        let goose = Modes::from_session(&goose(), "goose").unwrap();
        assert_eq!(under(&goose, None, Ceiling::Ask), None);
        assert_eq!(under(&goose, Some("auto"), Ceiling::Auto), None);
        // Held read only: the read-only mode, else the asking one, else nothing.
        assert_eq!(claude.careful().map(|m| m.id.as_str()), Some("plan"));
        assert_eq!(codex.careful().map(|m| m.id.as_str()), Some("read-only"));
        assert_eq!(goose.careful(), None);
        let ask = json!({"modes": {"currentModeId": "auto", "availableModes": [
            {"id": "auto", "name": "Auto"}, {"id": "default", "name": "Default"}]}});
        let ask = Modes::from_session(&ask, "claude").unwrap();
        assert_eq!(ask.careful().map(|m| m.id.as_str()), Some("default"));
        // An agent without Auto keeps its mode for a bot that wants Auto: a ceiling never frees it.
        let gemini = json!({"modes": {"currentModeId": "default", "availableModes": [
            {"id": "default", "name": "Default"}, {"id": "autoEdit", "name": "Auto Edit"}, {"id": "yolo", "name": "YOLO"},
        ]}});
        let mut gemini = Modes::from_session(&gemini, "gemini").unwrap();
        assert_eq!(under(&gemini, Some(AUTO), Ceiling::Auto).as_deref(), Some("default"));
        assert_eq!(under(&gemini, Some("yolo"), Ceiling::Auto).as_deref(), Some("autoEdit"));
        // Lowered from Auto Edit to ask, it goes back there on the bot's own turn, and no further under Auto.
        gemini.current = Some("default".into());
        gemini.lowered_from = Some("autoEdit".into());
        assert_eq!(under(&gemini, Some(AUTO), Ceiling::Auto).as_deref(), Some("autoEdit"));
        assert_eq!(switch(Some(&gemini), Some(AUTO)), Switch::To(&gemini.list[1]));
        // A fallback step without the bot's mode: no freer than the bot's, as its stand-in.
        assert_eq!(under(&codex, Some("plan"), Ceiling::Auto).as_deref(), Some("read-only"));
        assert_eq!(under(&codex, Some("build"), Ceiling::Auto), None, "how free the bot's mode is can't be told");
    }

    #[test]
    fn auto_on_an_agent_without_one_never_stays_freer_than_auto() {
        let gemini = |current: &str| {
            let modes = json!({"modes": {"currentModeId": current, "availableModes": [
                {"id": "default", "name": "Default"}, {"id": "autoEdit", "name": "Auto Edit"}, {"id": "yolo", "name": "YOLO"},
            ]}});
            Modes::from_session(&modes, "gemini").unwrap()
        };
        assert_eq!(to(&gemini("yolo"), Some(AUTO)).as_deref(), Some("autoEdit"), "opened in YOLO");
        assert_eq!(to(&gemini("default"), Some(AUTO)), None, "a careful mode it's in stays");
        let mut lowered = gemini("default");
        lowered.lowered_from = Some("yolo".into());
        assert_eq!(to(&lowered, Some(AUTO)).as_deref(), Some("autoEdit"), "nor goes back to YOLO after a ceiling");
        // Nothing no freer than Auto to go to: it keeps its mode, as before.
        let only = json!({"modes": {"currentModeId": "yolo", "availableModes": [{"id": "yolo", "name": "YOLO"}, {"id": "x", "name": "x"}]}});
        assert_eq!(to(&Modes::from_session(&only, "other").unwrap(), Some(AUTO)), None);
        // A mode that can't be ranked (OpenCode's `build`) isn't taken for a freer one.
        let opencode = json!({"modes": {"currentModeId": "build", "availableModes": [{"id": "build", "name": "build"}, {"id": "plan", "name": "plan"}]}});
        assert_eq!(to(&Modes::from_session(&opencode, "opencode").unwrap(), Some(AUTO)), None);
    }

    #[test]
    fn a_bot_without_a_mode_goes_back_to_the_one_its_session_opened_in() {
        let mut claude = Modes::from_session(&claude(), "claude").unwrap();
        assert_eq!(to(&claude, None), None);
        claude.current = Some("auto".into());
        assert_eq!(to(&claude, None).as_deref(), Some("default"));
    }

    #[test]
    fn clients_get_the_auto_mode_first_and_under_codyncs_name() {
        let codex = Modes::from_session(&codex(), "codex").unwrap().catalog();
        let ids: Vec<&str> = codex.as_array().unwrap().iter().filter_map(|m| m["id"].as_str()).collect();
        assert_eq!(ids, ["auto", "read-only", "workspace", "agent-full-access"]);
        assert_eq!(codex[0]["name"], "Auto review");
        let claude = Modes::from_session(&claude(), "claude").unwrap().catalog();
        assert_eq!(claude[0]["id"], "auto");
        assert_eq!(
            claude[1],
            json!({"id": "default", "name": "Manual", "description": "Always ask before making changes."})
        );
        // A description that already ends a sentence keeps its own mark.
        assert_eq!(sentence("Plan first!".into()), "Plan first!");
    }

    #[test]
    fn only_the_modes_that_never_ask_ask_nothing() {
        for free in ["bypassPermissions", "agent-full-access", "yolo", APPROVE] {
            assert!(asks_nothing(Some(free)), "{free}");
        }
        for careful in
            [None, Some("plan"), Some("default"), Some("acceptEdits"), Some(AUTO), Some(ASK), Some("approve")]
        {
            assert!(!asks_nothing(careful), "{careful:?}");
        }
    }

    #[test]
    fn ask_me_and_approve_automatically_keep_any_agents_opening_mode() {
        let opencode = json!({"modes": {"currentModeId": "build", "availableModes": [{"id": "build", "name": "build"}, {"id": "plan", "name": "plan"}]}});
        for (session, backend) in [(claude(), "claude"), (goose(), "goose"), (opencode, "opencode")] {
            let mut modes = Modes::from_session(&session, backend).unwrap();
            for wanted in [ASK, APPROVE] {
                assert_eq!(to(&modes, Some(wanted)), None, "{backend} stays in its own for {wanted}");
            }
            // Left for another mode, it goes back to the one it opened in.
            let opening = modes.opening.clone();
            modes.current = Some("plan".into());
            let back = to(&modes, Some(APPROVE));
            assert_eq!(back, opening.filter(|id| id != "plan"), "{backend}");
        }
        let claude = Modes::from_session(&claude(), "claude").unwrap();
        assert_eq!(claude.under(Some(APPROVE), Ceiling::Ask).map(|m| m.id.as_str()), Some("default"));
        // An agent with a mode by that id runs it (Kimi's Ask).
        let manual = json!({"modes": {"currentModeId": "code", "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]}});
        assert_eq!(to(&Modes::from_session(&manual, "kimi").unwrap(), Some(ASK)).as_deref(), Some("ask"));
    }
}
