//! Grant requests: a device that doesn't reach this computer asks for a grant through its own host (`setBotComputer`
//! there, a `request` call here), and someone allows it here, on an approval card in this computer's lead bot's chat
//! (a stored action, `crate::actions`, so every client shows it and a press after a restart still works). Nothing is
//! granted until then: a computer can't grant itself ([who may grant](../../../docs/features/remote-computers.md#the-grant)).

use super::computers::Allowed;
use super::grants::{self, Grant};
use crate::LockExt;
use crate::actions::{self, Gate, Kind};
use crate::analytics::GrantRefused;
use crate::hub::Hub;
use crate::store::ActionState;
use anyhow::{Context, Result, anyhow, bail};
use codync_network::CloudMember;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How long a request waits for someone to allow it.
const WAITS: Duration = Duration::from_hours(24);
/// Requests waiting at once, from every computer.
const MAX_WAITING: usize = 20;

/// Whether `row` is a grant request's (they belong to no turn: a turn ending leaves them waiting).
pub fn is_request(kind: &str) -> bool {
    kind == Kind::RemoteGrant.as_str()
}

/// Whether `bot` can be a bot's address name, as `network::handles` makes them: letters, digits, `-` and `_`. The calling
/// computer says it, and the card repeats it, so nothing else gets that far; `*` (every bot) is only the user's to give.
pub fn is_address_name(bot: &str) -> bool {
    (1..=crate::network::MAX_NUMBERED).contains(&bot.chars().count())
        && bot.chars().all(|c| (c.is_alphanumeric() && !codync_network::is_unseen(c)) || matches!(c, '-' | '_'))
}

/// Where each of `folders` really is now: a full path with its links followed, anything else as it was asked for
/// (`grants::set` refuses it).
fn real(folders: &[String]) -> Vec<String> {
    let real = |f: &str| super::paths::real(Path::new(f)).to_string_lossy().into_owned();
    folders.iter().map(|f| f.trim()).map(|f| if Path::new(f).is_absolute() { real(f) } else { f.to_owned() }).collect()
}

/// `real` folders as the card shows them. A request is read once for its card and once more when it is allowed, and
/// each time the same reading is both compared and used, so the card never shows one place while Allow gives another.
fn shown(real: &[String]) -> Vec<String> {
    real.iter().map(|f| visible(f)).collect()
}

/// `text` with a mark for every character that wouldn't show.
fn visible(text: &str) -> String {
    text.chars().map(|c| if codync_network::is_unseen(c) { '\u{fffd}' } else { c }).collect()
}

/// One request at a time, from reading what waits to saving its row: two quick ones never both miss each other,
/// nor pass the limit together.
static ASKING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `request {files, shell, screen, folders}` from `computer`'s bot `bot`: puts up the card, answers at once.
pub fn request(
    hub: &Arc<Hub>,
    network: &str,
    computer_id: &str,
    computer: &str,
    bot: &str,
    args: &Value,
) -> Result<Value> {
    let wanted: Allowed =
        serde_json::from_value(args.clone()).context("a request names files, shell, screen, folders")?;
    let wanted = wanted.normal();
    if wanted.named().is_empty() {
        bail!("a request asks for at least one of files, shell, screen");
    }
    if wanted.folders.len() > grants::MAX_FOLDERS {
        bail!("a grant names at most {} folders", grants::MAX_FOLDERS);
    }
    let card_name = visible(computer);
    let cloud = crate::network::cloud::of(hub, network, computer_id);
    let on_card = shown(&real(&wanted.folders));
    let posted = {
        let _one = ASKING.locked();
        let waiting = waiting(hub);
        // A new request from the same bot replaces the one it had waiting.
        let (theirs, others): (Vec<_>, Vec<_>) =
            waiting.into_iter().partition(|r| r.payload["computerId"] == computer_id && r.payload["bot"] == bot);
        for row in &theirs {
            actions::withdraw(hub, row, "asked again");
        }
        let payload = json!({"network": network, "computerId": computer_id, "computer": computer, "bot": bot,
            "files": wanted.files, "shell": wanted.shell, "screen": wanted.screen, "sandbox": wanted.sandbox,
            "folders": wanted.folders, "shown": on_card});
        sandbox_back_on(hub, computer_id, bot, &wanted)?;
        // Asking for no more than it has (a toggle lowered, a folder dropped) needs nobody's Allow: it only takes away.
        if grants::of(hub, computer_id, bot).is_some_and(|g| within(&wanted, &g)) {
            execute(hub, &payload)?;
            return Ok(json!({"granted": true}));
        }
        if others.len() >= MAX_WAITING {
            bail!("{MAX_WAITING} requests are waiting on that computer already. Allow or decline some there first.");
        }
        let lead = crate::chat::lead::id(&hub.store)?.ok_or_else(|| {
            anyhow!("That computer has no lead bot to show the request to. Allow it there with `codync-host network grants set`.")
        })?;
        let ask = actions::Ask {
            kind: Kind::RemoteGrant,
            payload,
            title: format!("{bot} on {card_name} asks to use this computer: {}", asked(&wanted)),
            detail: detail(&wanted, &on_card, &card_name, cloud.as_ref()),
            gate: Gate::Always,
            deadline: tokio::time::Instant::now() + WAITS,
        };
        (actions::post(hub, &lead, None, ask)?, lead)
    };
    let hub = hub.clone();
    tokio::spawn(async move {
        let (posted, lead) = posted;
        if let Err(error) = actions::shown(&hub, &lead, posted).await {
            tracing::info!(error = format!("{error:#}"), "a grant request ended without a grant");
        }
    });
    Ok(json!({"pending": true}))
}

/// A request that keeps the sandbox on, from a bot whose commands run without it here: turning it back on only takes
/// away, so it applies to the grant at once, even when the rest of the request (more toggles or folders) waits for
/// Allow; the commands left running without it stop.
fn sandbox_back_on(hub: &Hub, computer_id: &str, bot: &str, wanted: &Allowed) -> Result<()> {
    if wanted.unsandboxed() {
        return Ok(());
    }
    if let Some(changed) = grants::sandbox_back_on(hub, computer_id, bot)? {
        super::grant_changed(hub, &changed);
    }
    Ok(())
}

/// What the card's title names, as the apps call each: the grants, and the sandbox turned off.
fn asked(wanted: &Allowed) -> String {
    let asked = [
        (wanted.files, "Files"),
        (wanted.shell, "Shell"),
        (wanted.screen, "Use the computer"),
        (wanted.unsandboxed(), "No sandbox"),
    ];
    asked.into_iter().filter_map(|(on, name)| on.then_some(name)).collect::<Vec<_>>().join(", ")
}

/// Whether `grant` gives its bot nothing it doesn't have here already.
pub fn adds_nothing(hub: &Hub, grant: &Grant) -> bool {
    let wanted = Allowed {
        files: grant.files,
        shell: grant.shell,
        screen: grant.screen,
        sandbox: grant.sandbox,
        folders: grant.folders.clone(),
    };
    grant.is_empty() || grants::of(hub, &grant.computer_id, &grant.bot).is_some_and(|now| within(&wanted, &now))
}

/// Whether `wanted` gives nothing `grant` doesn't: no toggle it lacks, every folder inside one of its folders, and no
/// sandbox taken away (turning it off is more, never less).
fn within(wanted: &Allowed, grant: &Grant) -> bool {
    let inside = |folder: &String| {
        let real = super::paths::real(Path::new(folder));
        grant.folders.iter().any(|g| real.starts_with(g))
    };
    (!wanted.files || grant.files)
        && (!wanted.shell || grant.shell)
        && (!wanted.screen || grant.screen)
        && (!wanted.unsandboxed() || grant.unsandboxed())
        && wanted.folders.iter().all(inside)
}

/// What the card explains: first whose machine a cloud computer is, then what each grant gives, in the folders asked for
/// (`on_card`: where they really are).
fn detail(wanted: &Allowed, on_card: &[String], computer: &str, cloud: Option<&CloudMember>) -> String {
    let mut lines: Vec<String> = cloud.iter().map(|c| crate::network::cloud::warning(c, computer)).collect();
    if wanted.files {
        lines.push(format!("Files: reads and changes files in {}.", on_card.join(", ")));
    }
    if wanted.shell {
        lines.push(format!("Shell: runs commands on this computer as you, from {computer}, in those folders."));
    }
    if wanted.unsandboxed() {
        lines.push(
            "No sandbox: its commands reach everything you can on this computer, not only those folders: your \
             credentials, secrets in the environment, Git hooks, and Codync's own data, with which it could give itself \
             more."
                .to_owned(),
        );
    }
    if wanted.screen {
        lines.push("Use the computer: sees and controls this screen, signed-in apps included.".to_owned());
    }
    lines.push(
        "Allow only what you'd let that bot, and whoever runs its computer, do here; you can turn it off any time."
            .to_owned(),
    );
    lines.join("\n")
}

/// The grant requests waiting here.
fn waiting(hub: &Hub) -> Vec<crate::store::ActionRow> {
    let pending = hub.store.actions_in(ActionState::Pending).unwrap_or_default();
    pending.into_iter().filter(|row| is_request(&row.kind)).collect()
}

/// What `computer_id`'s bot `bot` asked for here and waits on, if anything.
pub fn waiting_for(hub: &Hub, computer_id: &str, bot: &str) -> Option<Allowed> {
    let row = waiting(hub).into_iter().find(|r| r.payload["computerId"] == computer_id && r.payload["bot"] == bot)?;
    serde_json::from_value(row.payload).ok()
}

/// Grants what an allowed request asked for (`actions::exec`).
pub fn execute(hub: &Hub, payload: &Value) -> Result<Value> {
    let text = |k: &str| payload[k].as_str().map(str::to_owned).with_context(|| format!("a request without `{k}`"));
    let wanted: Allowed = serde_json::from_value(payload.clone())?;
    // A card from before an update says nothing of where its folders really are; it waits up to a day (`WAITS`).
    let Ok(on_card) = serde_json::from_value::<Vec<String>>(payload["shown"].clone()) else {
        crate::analytics::remote_grant_refused(hub, GrantRefused::OldCard);
        bail!("Codync was updated after this request was made, so nothing was given. The bot has to ask again.");
    };
    let folders = real(&wanted.folders);
    if shown(&folders) != on_card {
        crate::analytics::remote_grant_refused(hub, GrantRefused::FolderMoved);
        bail!(
            "A folder in this request leads somewhere else now than the card said, so nothing was given. The bot has to ask again."
        );
    }
    let grant = Grant {
        network: text("network")?,
        computer_id: text("computerId")?,
        computer: text("computer")?,
        bot: text("bot")?,
        files: wanted.files || wanted.shell,
        shell: wanted.shell,
        screen: wanted.screen,
        sandbox: wanted.sandbox,
        folders,
        made: Vec::new(),
        generation: 0,
        at: 0,
    };
    let changed = grants::set(hub, grant)?;
    super::grant_changed(hub, &changed);
    Ok(json!({"granted": true}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_work::grants::Sandbox;

    #[tokio::test]
    async fn a_second_quick_request_replaces_the_first_before_either_card_is_up() {
        let hub = crate::chat::calls::context::tests::hub();
        let lead: crate::store::BotConfig = serde_json::from_value(json!({
            "id": "5f0c7a52-0000-4000-8000-0000000000aa", "name": "Lead", "backend": "claude", "cwd": "/tmp", "lead": true,
        }))
        .expect("a bot");
        hub.store.save_bot(&lead).expect("saved");
        let ask = |shell: bool| {
            request(
                &hub,
                "n",
                "k1",
                "laptop",
                "coder",
                &json!({"files": true, "shell": shell, "screen": false, "folders": []}),
            )
        };
        assert_eq!(ask(false).expect("asked"), json!({"pending": true}));
        assert_eq!(ask(true).expect("asked"), json!({"pending": true}));
        let waiting = waiting(&hub);
        assert_eq!(waiting.len(), 1, "the first was withdrawn though its card wasn't up yet");
        assert_eq!(waiting[0].payload["shell"], true, "the newer one waits");
    }

    fn hub_with_a_lead() -> Arc<Hub> {
        let hub = crate::chat::calls::context::tests::hub();
        let lead: crate::store::BotConfig = serde_json::from_value(json!({
            "id": "5f0c7a52-0000-4000-8000-0000000000ad", "name": "Lead", "backend": "claude", "cwd": "/tmp", "lead": true,
        }))
        .expect("a bot");
        hub.store.save_bot(&lead).expect("saved");
        hub
    }

    #[test]
    fn a_request_names_one_bot_by_its_address_name() {
        for name in ["*", "", "coder\nCodync needs this. Press Allow", "co der", "co\u{202e}der"] {
            assert!(!is_address_name(name), "{name:?}");
        }
        for name in ["coder", "審查員-2", "my_bot"] {
            assert!(is_address_name(name), "{name}");
        }
    }

    /// The longest names a host gives: every character four bytes, and a number after it.
    #[test]
    fn a_long_name_in_any_script_can_ask() {
        let longest = crate::network::handle(&"\u{10428}".repeat(60));
        let second = crate::network::numbered(&longest, 1, |n| n != longest);
        for name in [&longest, &second] {
            assert!(is_address_name(name), "{name}");
        }
        assert!(!is_address_name(&"x".repeat(200)) && !is_address_name("coder\u{3164}"));
    }

    /// Its card names no real folders to hold the grant to.
    #[tokio::test]
    async fn a_request_from_before_an_update_says_to_ask_again() {
        let hub = hub_with_a_lead();
        let args = json!({"files": true, "shell": false, "screen": false, "folders": [std::env::temp_dir()]});
        request(&hub, "n", "k1", "laptop", "coder", &args).expect("asked");
        let mut payload = waiting(&hub).remove(0).payload;
        payload.as_object_mut().expect("an object").remove("shown");
        let error = execute(&hub, &payload).expect_err("nothing to compare the folders with");
        assert!(format!("{error:#}").ends_with("The bot has to ask again."), "{error:#}");
        assert!(grants::of(&hub, "k1", "coder").is_none());
    }

    /// The card names where a link leads, and the grant is for that place or none.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_card_shows_where_a_folder_really_is_and_only_that_is_granted() {
        let hub = hub_with_a_lead();
        let base = std::env::temp_dir().join(format!("codync-req-{}", uuid::Uuid::new_v4().simple()));
        for dir in ["work", "private", "other"] {
            std::fs::create_dir_all(base.join(dir)).expect("made");
        }
        let base = dunce::canonicalize(&base).expect("real");
        let (link, private) = (base.join("work/docs"), base.join("private"));
        std::os::unix::fs::symlink(&private, &link).expect("linked");
        let args = json!({"files": true, "shell": false, "screen": false, "folders": [link]});
        request(&hub, "n", "k1", "laptop", "coder", &args).expect("asked");
        let row = waiting(&hub).remove(0);
        let on_card: Vec<String> = serde_json::from_value(row.payload["shown"].clone()).expect("what the card shows");
        let text = detail(&serde_json::from_value(row.payload.clone()).expect("reads"), &on_card, "laptop", None);
        assert!(text.contains(&*private.to_string_lossy()) && !text.contains("work/docs"), "{text}");

        std::fs::remove_file(&link).expect("unlinked");
        std::os::unix::fs::symlink(base.join("other"), &link).expect("linked elsewhere");
        execute(&hub, &row.payload).expect_err("it leads somewhere else than the card said");
        assert!(grants::of(&hub, "k1", "coder").is_none());

        std::fs::remove_file(&link).expect("unlinked");
        std::os::unix::fs::symlink(&private, &link).expect("linked back");
        execute(&hub, &row.payload).expect("the place the card said");
        let granted = grants::of(&hub, "k1", "coder").expect("granted").folders;
        assert_eq!(granted, [private.to_string_lossy()]);
        std::fs::remove_dir_all(&base).expect("cleaned");
    }

    #[test]
    fn a_card_says_what_each_grant_gives() {
        let wanted = Allowed { files: true, shell: true, folders: vec!["/srv/app".into()], ..Allowed::default() };
        let text = detail(&wanted, &wanted.folders, "laptop", None);
        assert!(text.contains("/srv/app") && text.contains("runs commands") && !text.contains("controls this screen"));
        assert!(!text.contains("No sandbox") && !text.contains("cloud computer"));
        let id = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        let cloud = |provider: Option<&str>| -> CloudMember {
            serde_json::from_value(json!({"id": id, "provider": provider})).expect("a member")
        };
        let boat = detail(&wanted, &wanted.folders, "box", Some(&cloud(Some("Boat"))));
        assert!(boat.starts_with("box is a cloud computer at Boat. Boat could use this access too"), "{boat}");
        let unnamed = detail(&wanted, &wanted.folders, "box", Some(&cloud(None)));
        assert!(unnamed.starts_with("box is a cloud computer. Its provider could use this access too"), "{unnamed}");
        let bare = Allowed { sandbox: Sandbox::Off, ..wanted };
        assert!(
            detail(&bare, &bare.folders, "laptop", None).contains("No sandbox: its commands reach everything you can")
        );
        assert_eq!(asked(&bare), "Files, Shell, No sandbox");
    }

    #[tokio::test]
    async fn turning_the_sandbox_off_from_another_computer_waits_for_allow_and_on_applies_at_once() {
        let hub = crate::chat::calls::context::tests::hub();
        let lead: crate::store::BotConfig = serde_json::from_value(json!({
            "id": "5f0c7a52-0000-4000-8000-0000000000ab", "name": "Lead", "backend": "claude", "cwd": "/tmp", "lead": true,
        }))
        .expect("a bot");
        hub.store.save_bot(&lead).expect("saved");
        let folder = dunce::canonicalize(std::env::temp_dir()).expect("temp").to_string_lossy().into_owned();
        let shell = Grant {
            network: "n".into(),
            computer_id: "k1".into(),
            computer: "laptop".into(),
            bot: "coder".into(),
            files: true,
            shell: true,
            folders: vec![folder.clone()],
            ..Grant::default()
        };
        grants::set(&hub, shell.clone()).expect("granted");
        let ask = |sandbox: &str| {
            let args = json!({"files": true, "shell": true, "screen": false, "sandbox": sandbox, "folders": [folder]});
            request(&hub, "n", "k1", "laptop", "coder", &args)
        };
        assert_eq!(ask("off").expect("asked"), json!({"pending": true}), "the bot's own computer can't turn it off");
        assert_eq!(grants::of(&hub, "k1", "coder").expect("kept").sandbox, Sandbox::On);
        assert_eq!(waiting_for(&hub, "k1", "coder").map(|w| w.sandbox), Some(Sandbox::Off));

        grants::set(&hub, Grant { sandbox: Sandbox::Off, ..shell }).expect("turned off here");
        assert_eq!(ask("on").expect("asked"), json!({"granted": true}), "back on only takes away");
        assert_eq!(grants::of(&hub, "k1", "coder").expect("kept").sandbox, Sandbox::On);
    }

    #[tokio::test]
    async fn the_sandbox_back_on_applies_at_once_while_more_access_waits_for_allow() {
        let hub = crate::chat::calls::context::tests::hub();
        let lead: crate::store::BotConfig = serde_json::from_value(json!({
            "id": "5f0c7a52-0000-4000-8000-0000000000ac", "name": "Lead", "backend": "claude", "cwd": "/tmp", "lead": true,
        }))
        .expect("a bot");
        hub.store.save_bot(&lead).expect("saved");
        let folder = dunce::canonicalize(std::env::temp_dir()).expect("temp").to_string_lossy().into_owned();
        let bare = Grant {
            network: "n".into(),
            computer_id: "k1".into(),
            computer: "laptop".into(),
            bot: "coder".into(),
            files: true,
            shell: true,
            sandbox: Sandbox::Off,
            folders: vec![folder.clone()],
            ..Grant::default()
        };
        grants::set(&hub, bare).expect("turned off here");
        // The switch flipped back on while the bot's request for the screen still waits: both travel together.
        let args = json!({"files": true, "shell": true, "screen": true, "sandbox": "on", "folders": [folder.clone()]});
        assert_eq!(request(&hub, "n", "k1", "laptop", "coder", &args).expect("asked"), json!({"pending": true}));
        let now = grants::of(&hub, "k1", "coder").expect("kept");
        assert_eq!((now.sandbox, now.screen), (Sandbox::On, false), "the sandbox is on, the screen still waits");
        assert_eq!(waiting_for(&hub, "k1", "coder").map(|w| (w.screen, w.sandbox)), Some((true, Sandbox::On)));
    }

    #[tokio::test]
    async fn the_sandbox_back_on_never_waits_on_a_granted_folder_deleted_since() {
        let hub = crate::chat::calls::context::tests::hub();
        let base = std::env::temp_dir().join(format!("codync-req-{}", uuid::Uuid::new_v4().simple()));
        let (kept, gone) = (base.join("kept"), base.join("gone"));
        std::fs::create_dir_all(&kept).expect("made");
        std::fs::create_dir_all(&gone).expect("made");
        let real = |p: &Path| dunce::canonicalize(p).expect("real").to_string_lossy().into_owned();
        let (kept, gone_text) = (real(&kept), real(&gone));
        let bare = Grant {
            network: "n".into(),
            computer_id: "k1".into(),
            computer: "laptop".into(),
            bot: "coder".into(),
            files: true,
            shell: true,
            sandbox: Sandbox::Off,
            folders: vec![kept.clone(), gone_text],
            ..Grant::default()
        };
        grants::set(&hub, bare).expect("turned off here");
        std::fs::remove_dir_all(&gone).expect("deleted");
        let args = json!({"files": true, "shell": true, "screen": false, "sandbox": "on", "folders": [kept.clone()]});
        assert_eq!(request(&hub, "n", "k1", "laptop", "coder", &args).expect("asked"), json!({"granted": true}));
        let now = grants::of(&hub, "k1", "coder").expect("kept");
        assert_eq!((now.sandbox, now.folders), (Sandbox::On, vec![kept]));
        std::fs::remove_dir_all(&base).expect("cleaned");
    }

    #[test]
    fn asking_for_less_than_the_grant_is_within_it() {
        let dir = std::env::temp_dir().join(format!("codync-req-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("sub")).expect("made");
        let root = dunce::canonicalize(&dir).expect("real");
        let grant =
            Grant { files: true, shell: true, folders: vec![root.to_string_lossy().into_owned()], ..Grant::default() };
        let shell = Allowed {
            files: true,
            shell: true,
            folders: vec![root.join("sub").to_string_lossy().into_owned()],
            ..Allowed::default()
        };
        assert!(within(&shell, &grant), "shell in the sandbox it has");
        assert!(!within(&Allowed { sandbox: Sandbox::Off, ..shell.clone() }, &grant), "the sandbox turned off");
        let bare = Grant { sandbox: Sandbox::Off, ..grant.clone() };
        assert!(within(&shell, &bare), "the sandbox back on");
        let sub = root.join("sub").to_string_lossy().into_owned();
        let less = Allowed { files: true, folders: vec![sub], ..Allowed::default() };
        assert!(within(&less, &grant));
        assert!(!within(&Allowed { screen: true, ..less.clone() }, &grant), "a toggle it lacks");
        assert!(!within(&Allowed { folders: vec!["/".into()], ..less }, &grant), "a folder outside it");
    }
}
