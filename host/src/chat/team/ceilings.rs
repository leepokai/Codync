//! The ceiling a network rule holds a bot's work to while it works on another computer's text
//! ([ceilings](../../../../docs/features/codync-network.md#ceilings-auto-and-ask)): its agent's mode is no freer than
//! it, nothing is approved for it, and it calls only the host tools that read or answer the user.

use crate::LockExt;
use crate::chat::own_action::Approved;
use crate::store::{BotConfig, Store};
use anyhow::{Result, bail};
use codync_agent::modes::{Ceiling, Modes};
use codync_network::Access;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::watch;

/// The only host tools a bot under a ceiling may call: each reads, speaks to the user in this turn, or messages another
/// bot or thread, which carries the turn's level on (docs/features/conversations.md#sending-on-from-a-held-side-session).
/// Anything else (a routine, background work, a follow-up, the bot's instructions, skills, fallbacks or memory, a dev
/// server, the team) could act later or elsewhere without the ceiling, so it is refused, and so is any tool added
/// after this list: a new tool is held until it is listed here.
const UNDER_CEILING: [&str; 24] = [
    "report_conclusion",
    "send_message",
    "send_file",
    "request_decision",
    "react",
    "publish_artifact",
    "list_artifacts",
    "list_agents",
    "list_dev_servers",
    "dev_server_logs",
    "work_status",
    "recall_task",
    "list_routines",
    "read_progress",
    "list_bots",
    "list_team",
    "search_memory",
    "search_history",
    "read_memory",
    // The `remote` tools that only read (`remote_work::tools::READS`).
    "remote_computers",
    "remote_read",
    "remote_screen_tools",
    "remote_glob",
    "remote_grep",
];

/// Whether a network rule leaves a bot free to use a mode that asks nothing, including Antigravity's Turbo.
pub fn access_allows_automatic_approval(access: Access) -> bool {
    access == Access::Allow
}

/// What holds a turn: the strictest of its parts is its ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    /// Who the bot is: an outside app's thread at its level (with the app's own words in it).
    pub own: Access,
    /// The level of its own app's words the turn handles, below the thread's when the app held them lower
    /// (`accessLimit`). Apart from `own`, which is also Ask where Auto has no sandbox to run in: that is about this
    /// thread's agent, not about what the words may ask of another.
    pub said: Access,
    /// The levels of other parties' messages the turn handles (docs/plans/trust-domains.md): what it sends on carries
    /// it, so a message never reaches further than its sender could.
    pub carried: Access,
    /// What goes back to the other side of its conversation: the levels of what others said to its session, in this turn
    /// (then in `carried` too) or one before it (`conversation::with_others`). What holds that side's own words
    /// ([`Self::of_side`]) isn't in it: where that side reads the answer, its own computer's rules hold it.
    pub others: Access,
    /// This computer's own row (`access::local_level`), for a message from another of its bots or threads: it holds the
    /// turn that handles the message and nothing that turn sends on, which the row holds again where it applies.
    pub row: Access,
}

impl Hold {
    pub const FREE: Self = Self {
        own: Access::Allow,
        said: Access::Allow,
        carried: Access::Allow,
        others: Access::Allow,
        row: Access::Allow,
    };

    /// Clamps `Access::Deny` to `Access::Ask` so a message/thread hold never fails open as unheld.
    const fn clamp_ceiling(access: Access) -> Access {
        match access {
            Access::Deny => Access::Ask,
            other => other,
        }
    }

    /// Held by a message, report or question carried into a turn: messaging tools stay open and carry `access` on.
    pub const fn message(access: Access) -> Self {
        let access = Self::clamp_ceiling(access);
        Self { carried: access, others: access, ..Self::FREE }
    }

    /// Held in a conversation by what holds its other side's words here: the rules for it, and the level it wrote at.
    /// What the turn sends on to others carries `access`, what goes back to that side doesn't.
    pub const fn of_side(access: Access) -> Self {
        Self { carried: Self::clamp_ceiling(access), ..Self::FREE }
    }

    /// Held in a thread by its own app's words (`said`) and the others' messages it handles (`carried`).
    pub const fn thread(said: Access, carried: Access) -> Self {
        let (said, carried) = (Self::clamp_ceiling(said), Self::clamp_ceiling(carried));
        Self { own: said, said, carried, others: carried, ..Self::FREE }
    }

    /// Held by this computer's own row at `row` too.
    pub const fn with_row(self, row: Access) -> Self {
        Self { row: Self::clamp_ceiling(row), ..self }
    }

    /// What holds the turn's work alone: nothing of what others said to its session ([`Self::others`]).
    pub const fn without_others(self) -> Self {
        Self { others: Access::Allow, ..self }
    }

    /// Held by the thread's own level `own` too.
    pub fn under(self, own: Access) -> Self {
        Self { own: crate::access::stricter(self.own, Self::clamp_ceiling(own)), ..self }
    }

    /// The hold of a turn held to `self` once a message that holds one to `other` joined it.
    pub fn joined(self, other: Self) -> Self {
        let stricter = crate::access::stricter;
        Self {
            own: stricter(self.own, other.own),
            said: stricter(self.said, other.said),
            carried: stricter(self.carried, other.carried),
            others: stricter(self.others, other.others),
            row: stricter(self.row, other.row),
        }
    }

    pub fn access(self) -> Access {
        crate::access::stricter(self.without_row(), self.row)
    }

    /// The level of what the turn answers or reports: all that holds it but this computer's own row.
    pub fn without_row(self) -> Access {
        crate::access::stricter(self.own, self.carried)
    }

    /// What holds an answer the turn gives: all that holds the turn but this computer's own row.
    pub fn answer(self) -> Self {
        let others = crate::access::stricter(self.own, self.others);
        Self { carried: self.without_row(), others, ..Self::FREE }
    }

    /// What holds the turn another bot's answer held to `self` is read in: its level as a message's, and the row.
    pub fn of_answer(self) -> Self {
        self.answer().with_row(self.row)
    }

    /// Whether `self` is already at least as strict as `other` in every part: then a message requiring `other` may
    /// join a turn running under `self` without widening its permissions. A row holds the turn alone, so whatever
    /// holds it as strictly covers one.
    pub fn covers(self, other: Self) -> bool {
        let stricter = crate::access::stricter;
        stricter(self.own, other.own) == self.own
            && stricter(self.carried, other.carried) == self.carried
            && stricter(self.others, other.others) == self.others
            && stricter(self.access(), other.row) == self.access()
    }

    /// Whether this hold came from a message (or report/question).
    pub fn is_from_message(self) -> bool {
        crate::access::stricter(self.carried, self.row).is_ceiling()
    }
}

#[derive(Clone)]
struct SessionModes {
    agent: String,
    wanted: Option<String>,
    modes: Option<Modes>,
}

/// Each bot's ceiling and its agent's last-seen session modes, keyed by the bot whose turn runs (a thread's own id for
/// a thread); a bot nothing holds has no entry in `holds`.
#[derive(Default)]
pub struct Ceilings {
    /// Watched: what runs beside a bot's turns hears of a change ([`Self::stricter_than`]).
    holds: watch::Sender<HashMap<String, Hold>>,
    /// Live session modes seen on each bot's current agent. A session with no modes is recorded separately from one
    /// not yet opened. Agent identity scopes the list; the requested mode also scopes the displayed selection.
    modes: Mutex<HashMap<String, SessionModes>>,
}

impl Ceilings {
    /// Holds `bot` to `access`, as a side session held by its conversation is.
    #[cfg(test)]
    pub fn set(&self, bot: &str, access: Access) {
        self.hold(bot, Hold::message(access));
    }

    /// [`Self::set`], its parts apart. [`Hold::FREE`] clears any entry.
    pub fn hold(&self, bot: &str, hold: Hold) {
        self.holds.send_modify(|holds| {
            if hold == Hold::FREE {
                holds.remove(bot);
            } else {
                holds.insert(bot.to_owned(), hold);
            }
        });
    }

    /// Clears all state for a deleted bot.
    pub fn forget(&self, bot: &str) {
        self.hold(bot, Hold::FREE);
        self.modes.locked().remove(bot);
    }

    /// Records the modes `bot`'s running session listed (`None` when it opened with none).
    pub fn note_modes(&self, bot: &BotConfig, modes: Option<Modes>) {
        let session = SessionModes { agent: agent_key(bot), wanted: bot.mode.clone(), modes };
        self.modes.locked().insert(bot.id.clone(), session);
    }

    /// Only the matching agent and login can report the mode of a chat or thread.
    pub fn current_mode(&self, bot: &BotConfig) -> Option<String> {
        let key = agent_key(bot);
        let noted = self.modes.locked();
        let session = noted.get(&bot.id)?;
        if session.agent != key || session.wanted != bot.mode {
            return None;
        }
        session.modes.as_ref()?.current_catalog_id()
    }

    /// Whether `bot` (or one of its fallback agents) is known to be able to hold `access`, or its modes aren't read
    /// yet. False only when every agent in its chain is known to lack a mode careful enough for `access`.
    pub fn can_hold(&self, store: &Store, bot: &BotConfig, access: Access) -> bool {
        let Some(ceiling) = ceiling_of(access) else {
            return access == Access::Allow;
        };
        let noted = self.modes.locked().get(&bot.id).cloned();
        let live_for = |cfg: &BotConfig| noted.as_ref().filter(|s| s.agent == agent_key(cfg)).map(|s| &s.modes);
        if step_can_hold(store, bot, live_for(bot), ceiling) {
            return true;
        }
        (1..=bot.fallbacks.len()).any(|step| {
            let next = crate::agent::fallback::effective(bot, step);
            step_can_hold(store, &next, live_for(&next), ceiling)
        })
    }

    /// The ceiling `bot` works under, `Allow` under none.
    pub fn access(&self, bot: &str) -> Access {
        self.held(bot).access()
    }

    /// What holds `bot`'s turn.
    pub fn held(&self, bot: &str) -> Hold {
        held_in(&self.holds.borrow(), bot)
    }

    /// Waits until `bot` works under a ceiling stricter than `access`: at once where it already does.
    pub async fn stricter_than(&self, bot: &str, access: Access) {
        let stricter = |holds: &HashMap<_, _>| crate::access::stricter(access, held_in(holds, bot).access()) != access;
        // An error would say the sender is gone, and it is `self`'s own.
        let _ = self.holds.subscribe().wait_for(stricter).await;
    }

    /// The level what `bot`'s turn sends on carries: its messages' (`Allow` for none).
    pub fn carried(&self, bot: &str) -> Access {
        self.held(bot).carried
    }

    /// The level what `bot`'s turn tells another party goes at, beside what the rules give its app there: the
    /// strictest of the words it handles, its own app's included.
    pub fn passes_on(&self, bot: &str) -> Access {
        let held = self.held(bot);
        crate::access::stricter(held.said, held.carried)
    }

    /// What holds the answer `bot`'s turn gives ([`Hold::answer`]).
    pub fn answers_at(&self, bot: &str) -> Hold {
        self.held(bot).answer()
    }

    /// Whether `bot` works under a ceiling.
    pub fn holds(&self, bot: &str) -> bool {
        self.access(bot).is_ceiling()
    }

    /// Whether this bot may use a mode that asks nothing, including Antigravity's Turbo.
    pub fn allows_automatic_approval(&self, bot: &str) -> bool {
        access_allows_automatic_approval(self.access(bot))
    }

    /// Refuses `tool` to a bot under a ceiling unless it is one of [`UNDER_CEILING`].
    pub fn check_tool(&self, bot: &str, tool: &str) -> Result<()> {
        if !self.holds(bot) {
            return Ok(());
        }
        if !UNDER_CEILING.contains(&tool) {
            bail!(
                "{tool} isn't available in this turn: the user's access rules hold it to a lower level because of where the \
                 message it handles came from, and only reading and answering the user are. Tell the user what you would \
                 do instead."
            );
        }
        Ok(())
    }

    /// How what `bot` asks of Codync (a dev server, a team change, its agent's request outside a turn) is approved:
    /// without a card only in a mode that asks nothing (Bypass permissions, Full access, YOLO, Approve automatically:
    /// `codync_agent::modes::asks_nothing`), and never while a ceiling holds its work. Auto and the auto-edit modes
    /// still ask: they leave risky actions to the user.
    pub fn own_action(&self, bot: &BotConfig) -> Approved {
        match (codync_agent::modes::asks_nothing(bot.mode.as_deref()), self.holds(&bot.id)) {
            (true, false) => Approved::Mode,
            (true, true) => Approved::Ceiling,
            (false, _) => Approved::Card,
        }
    }

    /// Whether what `bot` asks of Codync goes ahead without a card ([`Self::own_action`]).
    pub fn approves_by_itself(&self, bot: &BotConfig) -> bool {
        self.own_action(bot) == Approved::Mode
    }

    /// Whether a request the agent asks outside a turn (`Actor::answer_background`) is approved: where its mode asks
    /// nothing ([`Self::approves_by_itself`]), but never on Antigravity's Turbo, which is its own launch flag: what
    /// `agy` still asks there is never Codync's to answer.
    pub fn approves_in_background(&self, bot: &BotConfig) -> bool {
        self.approves_by_itself(bot) && !codync_agent::turbo::is_mode(&bot.backend, bot.mode.as_deref())
    }

    /// Whether a request the agent itself asks in a turn is approved without a card: only on an agent without modes
    /// set to Approve automatically ([`codync_agent::modes::APPROVE`]), and never under a ceiling. In any of its own
    /// modes, what the agent asks comes to the user: that mode decided it should.
    pub fn approves_agent_requests(&self, bot: &BotConfig) -> bool {
        codync_agent::modes::approves_requests(bot.mode.as_deref()) && !self.holds(&bot.id)
    }
}

/// What holds `bot`'s turn in `holds`.
fn held_in(holds: &HashMap<String, Hold>, bot: &str) -> Hold {
    holds.get(bot).copied().unwrap_or(Hold::FREE)
}

/// The mode ceiling a network or message access level imposes: `Allow` and `Deny` hold none.
pub fn ceiling_of(access: Access) -> Option<Ceiling> {
    match access {
        Access::Ask => Some(Ceiling::Ask),
        Access::Auto => Some(Ceiling::Auto),
        Access::Allow | Access::Deny => None,
    }
}

fn agent_key(cfg: &BotConfig) -> String {
    format!("{}\0{}\0{}", cfg.backend, cfg.command.as_deref().unwrap_or(""), cfg.login_profile.as_deref().unwrap_or(""))
}

/// Whether `cfg`'s agent is known to hold `ceiling`, or its modes haven't been read yet.
fn step_can_hold(store: &Store, cfg: &BotConfig, live: Option<&Option<Modes>>, ceiling: Ceiling) -> bool {
    let modes = match live {
        Some(Some(modes)) => Some(modes.clone()),
        Some(None) => return false,
        None => {
            let profile = crate::agent::login_profiles::of_bot(store, &cfg.backend, cfg);
            let Some(kept) = crate::agent::auth::kept_models(store, &cfg.backend, profile) else {
                return true;
            };
            let Some(list) = kept["modes"].as_array() else { return true };
            if is_synthetic_own_modes(list) {
                return false;
            }
            Modes::from_session(&json!({"modes": {"availableModes": list}}), &cfg.backend)
        }
    };
    let Some(modes) = modes else { return false };
    let wanted =
        if codync_agent::turbo::is_mode(&cfg.backend, cfg.mode.as_deref()) { None } else { cfg.mode.as_deref() };
    modes.under(wanted, ceiling).is_some() || (ceiling == Ceiling::Auto && modes.under(wanted, Ceiling::Ask).is_some())
}

/// `auth::models::offer_own_modes` fills an agent with no modes of its own with Codync's `ask` and `approveAll`:
/// those aren't ACP session modes `sync_mode_under` can switch to.
fn is_synthetic_own_modes(list: &[serde_json::Value]) -> bool {
    list.len() == 2 && list[0]["id"] == codync_agent::modes::ASK && list[1]["id"] == codync_agent::modes::APPROVE
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every tool a bot under a ceiling may call is one a host server offers, so a rename can't leave the list
    /// holding a name nothing answers to while the renamed tool is refused.
    #[test]
    fn the_tools_allowed_under_a_ceiling_exist() {
        let offered: Vec<String> = [
            crate::mcp::chat_tools(),
            crate::routines::tools(),
            crate::chat::team::tools(),
            crate::chat::manage::tools(),
            crate::chat::memory::tools(),
            crate::remote_work::tools::tools(),
        ]
        .iter()
        .flat_map(|t| t.as_array().cloned().unwrap_or_default())
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
        for tool in UNDER_CEILING {
            assert!(offered.iter().any(|t| t == tool), "{tool} isn't a host tool");
        }
    }

    #[test]
    fn only_approve_automatically_answers_the_agents_requests_and_never_under_a_ceiling() {
        let bot = |backend: &str, mode: &str| -> BotConfig {
            serde_json::from_value(serde_json::json!({"id": "a", "name": "A", "backend": backend, "mode": mode}))
                .expect("a bot")
        };
        let ceilings = Ceilings::default();
        // Antigravity's Turbo is its own launch flag: what agy still asks goes to the user, never answered by Codync.
        assert!(!ceilings.approves_agent_requests(&bot("antigravity", "bypassPermissions")));
        assert!(!ceilings.approves_agent_requests(&bot("claude", "bypassPermissions")));
        assert!(ceilings.approves_agent_requests(&bot("custom", codync_agent::modes::APPROVE)));
        // Nor outside a turn: Claude's own bypass mode still is, as before.
        assert!(!ceilings.approves_in_background(&bot("antigravity", "bypassPermissions")));
        assert!(ceilings.approves_in_background(&bot("claude", "bypassPermissions")));
        ceilings.set("a", Access::Ask);
        assert!(!ceilings.allows_automatic_approval("a"));
        assert!(!ceilings.approves_agent_requests(&bot("custom", codync_agent::modes::APPROVE)));
        ceilings.set("a", Access::Allow);
        assert!(ceilings.allows_automatic_approval("a"));
        assert!(!access_allows_automatic_approval(Access::Deny));
    }

    #[test]
    fn a_ceiling_holds_every_tool_but_reading_and_answering_until_it_is_lifted() {
        let ceilings = Ceilings::default();
        ceilings.set("a", Access::Ask);
        assert!(ceilings.check_tool("a", "send_message").is_ok(), "what it sends carries the level on");
        let refused = ceilings.check_tool("a", "a_tool_added_later").expect_err("held until it is listed");
        assert!(refused.to_string().contains("the user's access rules hold it"), "{refused}");
        let refused = ceilings.check_tool("a", "save_routine").expect_err("it would run without the ceiling");
        assert!(refused.to_string().contains("save_routine isn't available"), "{refused}");
        assert!(ceilings.check_tool("a", "list_routines").is_ok(), "reading changes nothing");
        assert!(ceilings.check_tool("b", "save_routine").is_ok(), "another bot's turn isn't held");
        ceilings.set("a", Access::Allow);
        assert!(!ceilings.holds("a"));
        assert!(ceilings.check_tool("a", "save_routine").is_ok());
    }

    #[test]
    fn a_turn_holds_its_own_level_and_what_its_messages_carry_apart() {
        let ceilings = Ceilings::default();
        // An app's thread at Ask handling the user's words: held, but what it sends on carries nothing of a message.
        ceilings.hold("t", Hold::thread(Access::Ask, Access::Allow));
        assert_eq!((ceilings.access("t"), ceilings.carried("t")), (Access::Ask, Access::Allow));
        assert!(!ceilings.held("t").is_from_message());
        // Messaging tools are allowed under every hold: what they send carries its level on.
        assert!(ceilings.check_tool("t", "send_message").is_ok());
        assert!(ceilings.check_tool("t", "save_routine").is_err());
        // Handling an app's message at Auto: held to Auto, and what it sends on carries Auto.
        ceilings.hold("t", Hold::message(Access::Auto));
        assert_eq!((ceilings.access("t"), ceilings.carried("t")), (Access::Auto, Access::Auto));
        assert!(ceilings.held("t").is_from_message());
        assert!(ceilings.check_tool("t", "send_message").is_ok());
        // A side session held by its conversation: what it answers or tells others goes at that level, one bot further.
        ceilings.set("t", Access::Ask);
        assert_eq!(ceilings.carried("t"), Access::Ask);
        assert_eq!((ceilings.held("t").without_row(), ceilings.passes_on("t")), (Access::Ask, Access::Ask));
        assert!(ceilings.check_tool("t", "send_message").is_ok());
        // `covers`: a freer turn never covers a stricter hold; a stricter turn covers a freer one.
        assert!(!Hold::FREE.covers(Hold::message(Access::Ask)));
        assert!(Hold::message(Access::Ask).covers(Hold::FREE));
        assert!(Hold::message(Access::Ask).covers(Hold::message(Access::Auto)));
        assert!(!Hold::thread(Access::Ask, Access::Allow).covers(Hold::message(Access::Ask)));
        assert!(Hold::thread(Access::Ask, Access::Allow).covers(Hold::thread(Access::Auto, Access::Allow)));
        ceilings.hold("t", Hold::FREE);
        assert!(!ceilings.holds("t"));
    }

    #[test]
    fn can_hold_refuses_agents_known_to_lack_a_careful_mode() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("store");
        let bot: BotConfig =
            serde_json::from_value(json!({"id": "t1", "name": "T", "backend": "custom", "cwd": "/tmp"})).expect("bot");
        let ceilings = Ceilings::default();
        // Unknown modes: allowed until the session reports them.
        assert!(ceilings.can_hold(&store, &bot, Access::Ask));
        // Session opened with no modes: cannot hold Ask or Auto, still holds Allow.
        ceilings.note_modes(&bot, None);
        assert!(!ceilings.can_hold(&store, &bot, Access::Ask));
        assert!(!ceilings.can_hold(&store, &bot, Access::Auto));
        assert!(ceilings.can_hold(&store, &bot, Access::Allow));
        // Reconfiguring to another backend drops the stale modes of the old agent.
        let mut switched = bot.clone();
        switched.backend = "claude".into();
        assert!(ceilings.can_hold(&store, &switched, Access::Ask));
        // Session with a careful mode: holds Ask and Auto.
        let modes = Modes::from_session(
            &json!({"modes": {"availableModes": [{"id": "default", "name": "Default"}, {"id": "bypassPermissions", "name": "Bypass"}]}}),
            "claude",
        );
        ceilings.note_modes(&bot, modes);
        assert!(ceilings.can_hold(&store, &bot, Access::Ask));
        assert!(ceilings.can_hold(&store, &bot, Access::Auto));
        // Session with only bypass: cannot hold Ask or Auto.
        let only_bypass = Modes::from_session(
            &json!({"modes": {"availableModes": [{"id": "bypassPermissions", "name": "Bypass"}]}}),
            "claude",
        );
        ceilings.note_modes(&bot, only_bypass);
        assert!(!ceilings.can_hold(&store, &bot, Access::Ask));
        ceilings.forget("t1");
        assert!(ceilings.can_hold(&store, &bot, Access::Ask), "forgotten modes are unknown again");
        // Deny in a message/thread hold clamps to Ask (fail closed, never unheld Allow).
        assert_eq!(Hold::message(Access::Deny).access(), Access::Ask);
        assert_eq!(Hold::thread(Access::Deny, Access::Allow).access(), Access::Ask);
    }

    /// An app's own words held to Ask join a turn at Auto (Ask for want of a sandbox): from then on the turn passes on
    /// at Ask, and the hold a restart saves says so.
    #[test]
    fn a_message_that_joins_a_turn_holds_what_it_passes_on() {
        let running = Hold::thread(Access::Auto, Access::Allow).under(Access::Ask);
        let joined = running.joined(Hold::thread(Access::Ask, Access::Allow));
        assert_eq!((joined.own, joined.said, joined.carried), (Access::Ask, Access::Ask, Access::Allow));
        let ceilings = Ceilings::default();
        ceilings.hold("t", joined);
        assert_eq!(ceilings.passes_on("t"), Access::Ask);
        assert_eq!(running.joined(Hold::FREE), running, "a message at the turn's level changes nothing");
    }

    /// The rules for whoever asked hold the turn and what it sends to others. Its answer to them carries what others said
    /// and nothing of that, told apart also where both are at one level, as they are by default.
    #[test]
    fn an_answer_carries_what_others_said_and_not_what_holds_its_asker() {
        let ceilings = Ceilings::default();
        let asker = Hold::of_side(Access::Auto);
        ceilings.hold("t", asker);
        assert_eq!((ceilings.access("t"), ceilings.carried("t")), (Access::Auto, Access::Auto));
        let answer = ceilings.answers_at("t");
        assert_eq!((answer.access(), answer.others), (Access::Auto, Access::Allow));
        for other in [Access::Auto, Access::Ask] {
            ceilings.hold("t", asker.joined(Hold::message(other)));
            let answer = ceilings.answers_at("t");
            assert_eq!((ceilings.access("t"), answer.access(), answer.others), (other, other, other));
            assert_eq!(answer.with_row(Access::Ask).of_answer().others, other, "one bot further, still the others'");
        }
        assert!(!asker.covers(Hold::message(Access::Auto)), "it would answer as if nobody else had spoken");
        assert!(asker.joined(Hold::message(Access::Auto)).covers(Hold::message(Access::Auto)));
        // What others said to an earlier turn of the session goes on with the answer, and holds this turn no further.
        ceilings.hold("t", Hold { others: Access::Ask, ..Hold::FREE });
        assert!(!ceilings.holds("t") && !ceilings.carried("t").is_ceiling());
        assert_eq!(ceilings.answers_at("t").others, Access::Ask);
        assert_eq!(Hold::of_side(Access::Deny).access(), Access::Ask, "a hold never opens up");
        // An outside app's thread answers with that app's words in it, whoever asked.
        assert_eq!(asker.under(Access::Ask).answer().others, Access::Ask);
    }

    /// This computer's own row holds the turn that handles the message, and nothing that turn reports or answers.
    #[test]
    fn this_computers_own_row_holds_the_turn_and_isnt_carried_on() {
        let ceilings = Ceilings::default();
        ceilings.hold("t", Hold::FREE.with_row(Access::Ask));
        assert_eq!(ceilings.access("t"), Access::Ask);
        assert!(ceilings.check_tool("t", "add_task").is_err() && ceilings.check_tool("t", "send_message").is_ok());
        assert_eq!((ceilings.carried("t"), ceilings.passes_on("t")), (Access::Allow, Access::Allow));
        assert_eq!(ceilings.held("t").without_row(), Access::Allow);
        assert!(ceilings.held("t").is_from_message());
        // Held by an app's words too, those are carried.
        let both = Hold::message(Access::Auto).with_row(Access::Ask);
        ceilings.hold("t", both);
        assert_eq!((ceilings.access("t"), ceilings.held("t").without_row()), (Access::Ask, Access::Auto));
        let row = Hold::FREE.with_row(Access::Ask);
        assert!(!Hold::FREE.covers(row) && Hold::message(Access::Ask).covers(row) && !row.covers(both));
        assert_eq!(Hold::FREE.with_row(Access::Deny).access(), Access::Ask, "a hold never opens up");
        assert_eq!(Hold::FREE.joined(row), row);
        let caution = super::super::caution(Access::Ask);
        assert!(!caution.contains("trusts less"), "a bot here isn't called a computer the user trusts less: {caution}");
    }
}
