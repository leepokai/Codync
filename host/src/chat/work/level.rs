//! A message's level ([message levels](../../../../docs/architecture/permissions.md#message-levels)): how far its
//! sender may go with the bot it reaches, kept on the message (`data.level`). The turn that handles it is held to it
//! (`Actor::hold_turn`), on whatever agent runs that turn and after a restart too, and what that turn sends on
//! carries it (`Ceilings::carried`). This computer's own words carry none.

use super::external::StartedBy;
use crate::access::{self, Level, Sender};
use crate::analytics::{self, Event};
use crate::chat::team::Hold;
use crate::chat::team::control::access::Scope;
use crate::chat::team::control::clients;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use codync_network::Access;
use serde_json::{Value, json};

/// The field of a message's `data` that holds its level.
pub const FIELD: &str = "level";

/// The field of an app's message (`data.mcp`) that says what the app itself held the call to (`StartedBy::limit`).
pub const LIMIT: &str = "limit";

/// The field of a message from another of this computer's bots or threads that says what this computer's own row held it
/// to ([`Hold::row`]): it holds the turn that handles it, and isn't carried on.
pub const ROW: &str = "rowLevel";

/// Marks an answer from another of this computer's bots or threads, whose own row holds the turn that reads it
/// ([`from_own`]).
pub const HERE: &str = "here";

/// Marks a message whose sender's turn was already carrying another party's ceiling: the recipient always carries it
/// on too, even inside the same app.
pub const CARRIED: &str = "carried";

/// Keeps `level` on the message `data`.
pub fn stamp(data: &mut Value, level: Access) {
    data[FIELD] = Level::of(level).word().into();
}

/// Keeps what holds the turn that handles the message `data` on it: what its sender's turn carried, and this computer's
/// own row.
pub fn stamp_hold(data: &mut Value, hold: Hold) {
    if hold.carried.is_ceiling() {
        stamp(data, hold.carried);
        data[CARRIED] = true.into();
    }
    stamp_row(data, hold.row);
}

/// Keeps what this computer's own row holds the message `data` to on it.
fn stamp_row(data: &mut Value, row: Access) {
    if row.is_ceiling() {
        data[ROW] = Level::of(row).word().into();
    }
}

/// This computer's own row (`access::local_level`) for a message between `parties`: Allow where an app started one of
/// them, which goes by the apps' rows instead.
pub fn own_row(hub: &Hub, parties: &[Option<&StartedBy>]) -> Level {
    if parties.iter().all(Option::is_none) { access::local_level(&hub.store) } else { Level::Allow }
}

/// Whether the message `data`, in a thread `by` started, is from another of this computer's own bots or threads
/// ([`own_row`]), whatever the row was as it was sent. The host's own word that a thread ended isn't, nor is an answer
/// from another computer, which goes by its network's rules.
pub fn from_own(by: Option<&StartedBy>, data: &Value) -> bool {
    let from = &data[super::names::FROM];
    let thread = from.is_object() && from["app"].is_null() && from["ended"] != true;
    by.is_none() && (thread || data[HERE] == true)
}

/// What this computer's own row held the message `data` to; a word this host doesn't know is Ask.
fn row_of(data: &Value) -> Access {
    let known = |word: &str| Level::parse(word).map_or(Access::Ask, Level::ceiling);
    match &data[ROW] {
        Value::Null => Access::Allow,
        word => word.as_str().map_or(Access::Ask, known),
    }
}

/// Whether the message `data` holds the turn that handles it.
pub fn holds(data: &Value) -> bool {
    of(data).is_ceiling() || row_of(data).is_ceiling()
}

/// The level the message `data` carries: what it was stamped with; one from outside this computer that says none,
/// or says one this host doesn't know, at Ask; any other message of this computer's at Allow.
pub fn of(data: &Value) -> Access {
    match data[FIELD].as_str() {
        Some(word) => Level::parse(word).map_or(Access::Ask, Level::ceiling),
        None if outside(data) => Access::Ask,
        None => Access::Allow,
    }
}

/// Whether an outside app wrote the message `data`, or one of its threads sent it. The host's own word that such a
/// thread ended isn't the app's.
fn outside(data: &Value) -> bool {
    let from = &data[super::names::FROM];
    data["mcp"].is_object() || (from["app"].is_object() && from["ended"] != true)
}

/// Who wrote the message `data`, when an outside party did (`StartedBy::mark` or `names::sign`). Returns `None`
/// when the sender's turn was carrying another party's ceiling (`CARRIED`), so the recipient always carries it on.
fn sender(store: &Store, data: &Value) -> Option<Sender> {
    if data[CARRIED] == true {
        return None;
    }
    let from = data["mcp"]["from"].as_str().or_else(|| data[super::names::FROM]["app"]["from"].as_str());
    from.and_then(|from| Sender::parse(store, from))
}

/// Whether `data` is an outside app's own message into a thread from another domain (so it must never cancel a
/// running turn that doesn't support `_session/steering`).
pub fn is_cross_domain_mcp(store: &Store, by: Option<&StartedBy>, data: &Value) -> bool {
    data["mcp"].is_object() && by.is_none_or(|by| sender(store, data) != by.sender(store))
}

/// What holds a turn of the thread `by` started (none: this computer's) that handles the messages `entries`: the
/// app's own words in its thread hold it as the thread's level does; everyone else's are carried on, and so is what the
/// app itself held its words to.
pub fn hold<'a>(store: &Store, by: Option<&StartedBy>, entries: impl IntoIterator<Item = &'a Value>) -> Hold {
    let own = by.and_then(|by| by.sender(store));
    entries.into_iter().fold(Hold::FREE, |hold, data| {
        let level = of(data);
        let row = access::stricter(hold.row, row_of(data));
        if own.is_some() && sender(store, data) == own {
            let limit = data["mcp"][LIMIT].as_str().and_then(Level::parse).map_or(Access::Allow, Level::ceiling);
            Hold::thread(access::stricter(hold.own, level), access::stricter(hold.carried, limit)).with_row(row)
        } else {
            Hold::thread(hold.own, access::stricter(hold.carried, level)).with_row(row)
        }
    })
}

/// Combines a thread's own ceiling (`work::ceiling_of`) with the hold from the entries its turn handles.
pub fn for_thread(own_ceiling: Access, entries_hold: Hold) -> Hold {
    entries_hold.under(own_ceiling)
}

/// The level `by` (none: this computer, Allow) holds on `owner` right now: `by.level` narrowed by any live access
/// rule matching `by` on `owner`, so lowering or revoking a rule takes effect immediately while an `accessLimit`
/// kept in `by.level` still holds. An app that was disconnected, expired or isn't let at `owner` any more: Deny.
pub fn domain_on_owner(hub: &Hub, owner: &BotConfig, by: Option<&StartedBy>) -> Level {
    let Some(by) = by else { return Level::Allow };
    let Some(who) = by.sender(&hub.store) else { return by.level };
    if let Sender::App(id) = &who
        && !clients::reaches(&hub.store, id, &owner.id)
    {
        return Level::Deny;
    }
    let rows = access::rows_for(hub, &who);
    let handle = hub.network.handle_of(&owner.id);
    access::on_bot_in(&rows, &who, owner, handle.as_deref()).min(by.level)
}

/// The level `by`'s rules give it on `target`, another bot than the `owner` of its thread `thread`, as the app's own
/// `send_message` is held: not its rule for `owner`, but no freer than what the thread keeps ([`kept_limit`]). An app
/// that was disconnected, or isn't let at `target`, reaches nothing.
pub fn on_other_bot(hub: &Hub, owner: &BotConfig, target: &BotConfig, by: &StartedBy, thread: &str) -> Level {
    let Some(who) = by.sender(&hub.store) else { return Level::Deny };
    if let Sender::App(id) = &who
        && !clients::reaches(&hub.store, id, &target.id)
    {
        return Level::Deny;
    }
    rule_on(hub, &who, target).min(kept_limit(hub, owner, by, thread))
}

/// What holds the thread `thread` that `by` started on `owner` whatever the user's rules become: what the app itself held
/// it to (`StartedBy::limit`), and the level it, or its running turn, is held to below the app's rule for `owner`.
/// Allow for none.
pub fn kept_limit(hub: &Hub, owner: &BotConfig, by: &StartedBy, thread: &str) -> Level {
    let held = by.level.min(Level::of(hub.ceilings.held(thread).said));
    let below = by.sender(&hub.store).is_some_and(|who| held < rule_on(hub, &who, owner));
    by.limit.unwrap_or(Level::Allow).min(if below { held } else { Level::Allow })
}

/// The level the user's rules give `who` on `bot` now.
fn rule_on(hub: &Hub, who: &Sender, bot: &BotConfig) -> Level {
    access::on_bot_in(&access::rows_for(hub, who), who, bot, hub.network.handle_of(&bot.id).as_deref())
}

/// How far the user lets messages from `from`'s app go in a thread of `to`'s app, when a row says so
/// (`access::between_apps`): it joins the `min`, and below Ask closes that direction. Allow without one.
pub fn between(hub: &Hub, from: Option<&StartedBy>, to: Option<&StartedBy>) -> Level {
    let sender = |by: Option<&StartedBy>| by.and_then(|by| by.sender(&hub.store));
    let (Some(from), Some(to)) = (sender(from), sender(to)) else { return Level::Allow };
    access::between_apps(&access::load(&hub.store), &from, &to).unwrap_or(Level::Allow)
}

/// Whether `by`'s outside app has the `allThreads` scope on this host.
pub fn has_all_threads(store: &Store, by: &StartedBy) -> bool {
    let Some(Sender::App(id)) = by.sender(store) else { return false };
    clients::has_scope(store, &id, Scope::AllThreads)
}

/// What trust domain `by` belongs to, for `cross_domain_message` analytics.
pub fn domain_kind(store: &Store, by: Option<&StartedBy>) -> &'static str {
    match by.and_then(|by| by.sender(store)) {
        None => "local",
        Some(Sender::App(_)) => "app",
        Some(Sender::Session(_)) => "session",
        Some(Sender::Cloud(_)) => "cloud",
    }
}

/// Whether `a` and `b` belong to the same trust domain (`None` = this computer).
pub fn same_domain(store: &Store, a: Option<&StartedBy>, b: Option<&StartedBy>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.sender(store).is_some_and(|a| b.sender(store) == Some(a)),
        _ => false,
    }
}

/// `cross_domain_message`'s `via` for a request to a bot: the tool's name before it became `send_message`, kept so the
/// event's history stays one series.
pub const VIA_BOT: &str = "message_bot";

/// Records a `cross_domain_message` analytics event (feature use only, never content).
pub fn record_cross_domain(
    hub: &Hub,
    from: Option<&StartedBy>,
    to: Option<&StartedBy>,
    via: &str,
    level: Level,
    outcome: &str,
) {
    if same_domain(&hub.store, from, to) {
        return;
    }
    let properties = json!({
        "from": domain_kind(&hub.store, from),
        "to": domain_kind(&hub.store, to),
        "via": via,
        "level": level.word(),
        "outcome": outcome,
    });
    analytics::capture(hub, Event::CrossDomainMessage, properties.as_object().cloned().unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn app(id: &str) -> StartedBy {
        StartedBy {
            client: id.into(),
            label: format!("App {id}"),
            level: Level::Ask,
            from: format!("app:{id}"),
            limit: None,
        }
    }

    fn store() -> Store {
        let dir = std::env::temp_dir().join(format!("codync-level-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        Store::open(&dir.join("test.db")).expect("a store")
    }

    /// What the app held its own call to stays with the thread and goes on with its words, whatever its rule for the
    /// thread's bot becomes.
    #[test]
    fn what_an_app_held_its_call_to_outlives_its_rule() {
        let hub = crate::chat::calls::context::tests::hub();
        let bot = |id: &str| crate::chat::calls::context::tests::bot(id, id, "/nowhere");
        clients::let_in(&hub.store, &["x"], &[]);
        let rule = |owner: &str| {
            let rows =
                json!([{"from": "app:x", "to": "a", "access": owner}, {"from": "app:x", "to": "*", "access": "allow"}]);
            hub.store.kv_set(access::KV, &rows.to_string()).expect("saved");
        };
        let limited = StartedBy { limit: Some(Level::Ask), ..app("x") };
        for owner in ["allow", "ask"] {
            rule(owner);
            assert_eq!(on_other_bot(&hub, &bot("a"), &bot("b"), &limited, "t"), Level::Ask, "{owner}");
            assert_eq!(kept_limit(&hub, &bot("a"), &limited, "t"), Level::Ask, "{owner}");
        }
        assert_eq!(
            on_other_bot(&hub, &bot("a"), &bot("b"), &app("x"), "t"),
            Level::Allow,
            "only its rule for a is Ask"
        );
        let mut data = json!({"text": "hi"});
        limited.mark(&mut data, "hi");
        assert_eq!(hold(&hub.store, Some(&app("x")), [&data]).carried, Access::Ask);
    }

    #[test]
    fn a_message_without_a_level_is_this_computers_unless_it_came_from_outside() {
        assert_eq!(of(&json!({"text": "hi"})), Access::Allow);
        assert_eq!(of(&json!({"text": "hi", "level": "auto"})), Access::Auto);
        // An app's words that lost their level, or name one this host doesn't know, are held, never let through.
        assert_eq!(of(&json!({"text": "hi", "mcp": {"label": "X"}})), Access::Ask);
        assert_eq!(of(&json!({"text": "hi", "fromThread": {"taskId": "t", "app": {"label": "X"}}})), Access::Ask);
        assert_eq!(of(&json!({"text": "hi", "level": "sometimes"})), Access::Ask);
        let ended = json!({"text": "Ended.", "fromThread": {"taskId": "t", "app": {"label": "X"}, "ended": true}});
        assert_eq!(of(&ended), Access::Allow, "Codync's word that it ended, not the app's");
        let mut data = json!({"text": "hi"});
        stamp(&mut data, Access::Auto);
        assert_eq!(data["level"], "auto");
    }

    #[test]
    fn only_an_answer_from_this_computer_goes_by_its_own_row() {
        assert!(from_own(None, &json!({"text": "fine", HERE: true})));
        assert!(!from_own(None, &json!({"text": "fine"})), "another computer's: its network's rules");
        assert!(!from_own(Some(&app("x")), &json!({"text": "fine", HERE: true})), "an app's thread");
    }

    #[test]
    fn an_apps_own_words_hold_its_thread_and_everyone_elses_are_carried_on() {
        let store = store();
        let hold = |by: Option<&StartedBy>, entries: &[&Value]| hold(&store, by, entries.iter().copied());
        let x = app("x");
        let mut own = json!({"text": "go on"});
        x.mark(&mut own, "go on");
        let mut other = json!({"text": "the API moved"});
        app("y").mark(&mut other, "the API moved");
        let user = json!({"text": "thanks"});
        let res = hold(Some(&x), &[&own, &user]);
        assert_eq!(res, Hold::thread(Access::Ask, Access::Allow));
        let res = hold(Some(&x), &[&own, &other]);
        assert_eq!(res, Hold::thread(Access::Ask, Access::Ask));
        // Same-app sibling thread message stays in `own` unless it was carrying another party's ceiling.
        let mut sibling =
            json!({"text": "done", "fromThread": {"taskId": "t", "app": {"from": "app:x"}}, "level": "ask"});
        assert_eq!(hold(Some(&x), &[&sibling]), Hold::thread(Access::Ask, Access::Allow));
        sibling[CARRIED] = true.into();
        assert_eq!(hold(Some(&x), &[&sibling]), Hold::thread(Access::Allow, Access::Ask));
        // This computer's thread: an app's words are carried, whoever wrote them.
        assert_eq!(hold(None, &[&own]).carried, Access::Ask);
        assert_eq!(hold(None, &[&user]), Hold::FREE);
        assert_eq!(
            for_thread(Access::Auto, Hold::message(Access::Ask)),
            Hold::message(Access::Ask).under(Access::Auto)
        );
        // Its own ceiling alone (Ask for want of a sandbox) isn't the level of any words.
        assert_eq!(for_thread(Access::Ask, Hold::thread(Access::Auto, Access::Allow)).said, Access::Auto);
    }

    #[test]
    fn domains_tell_apps_sessions_and_this_computer_apart() {
        let store = store();
        let same = |a: Option<&StartedBy>, b: Option<&StartedBy>| same_domain(&store, a, b);
        let x = app("x");
        let y = app("y");
        let session = |address: &str| StartedBy {
            client: "local".into(),
            label: address.into(),
            level: Level::Auto,
            from: format!("session:{address}"),
            limit: None,
        };
        let (s1, s2) = (session("a"), session("b"));
        assert!(same(None, None));
        assert!(same(Some(&x), Some(&x)));
        assert!(!same(Some(&x), Some(&y)));
        assert!(!same(Some(&s1), Some(&s2)), "sessions without a token are separate domains");
        assert!(!same(None, Some(&x)));
        assert_eq!(domain_kind(&store, None), "local");
        assert_eq!(domain_kind(&store, Some(&x)), "app");
        assert_eq!(domain_kind(&store, Some(&s1)), "session");
    }
}
