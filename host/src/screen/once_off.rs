//! Once, on GNOME and KDE: Remote screen turned off by hand used to keep bots from acting there too, and no longer does.
//! So nobody gets that silently, the bots that had **Use the computer** on have it turned off, and their chat says so.

use crate::LockExt;
use crate::hub::Hub;
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

const DONE: &str = "screen_apart_from_bots";

/// Runs it on the first portal desktop this computer has with this version. True once it's done.
pub(super) fn run(hub: &Arc<Hub>) -> bool {
    if hub.store.kv_get(DONE).is_some() {
        return true;
    }
    let off = *hub.screen.enabled.locked() == Some(false);
    let done = if off { turn_off(hub) } else { Ok(0) }.and_then(|bots| {
        hub.store.kv_set(DONE, "1")?;
        Ok(bots)
    });
    match done {
        Ok(bots) => {
            if bots > 0 {
                tracing::info!(bots, "turned Use the computer off where Remote screen was off");
                crate::analytics::computer_use_turned_off(hub, bots);
            }
            true
        }
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "couldn't turn Use the computer off where Remote screen was off"
            );
            false
        }
    }
}

fn turn_off(hub: &Arc<Hub>) -> Result<usize> {
    let on: Vec<String> = hub
        .store
        .bots()?
        .into_iter()
        .filter(|row| !row.deleted && row.config.computer)
        .map(|row| row.config.id)
        .collect();
    let text = format!(
        "Remote screen no longer stops bots on {}, so Use the computer was turned off for this bot. Turn it on to let it work while Remote screen is off.",
        crate::remote::managed::computer_name(&hub.store)
    );
    for bot in &on {
        if let Err(error) = hub.update_bot(&json!({"id": bot, "computer": false})) {
            // Its form has something else to fix, like a folder that is gone: that mustn't keep the switch on.
            tracing::warn!(bot, error = format!("{error:#}"), "turning only its computer switch off");
            switch_off(hub, bot)?;
        }
        super::notice(hub, bot, &text);
    }
    Ok(on.len())
}

/// Saves `bot`'s switch alone. Each of its calls reads it there.
fn switch_off(hub: &Arc<Hub>, bot: &str) -> Result<()> {
    {
        let _g = hub.emit_lock.locked();
        let Some(mut row) = hub.store.bot(bot)? else { return Ok(()) };
        row.config.computer = false;
        hub.store.save_bot(&row.config)?;
    }
    hub.emit_bot(bot);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::hub;
    use crate::store::{BotConfig, EntryKind, Lane};

    fn bot(hub: &Arc<Hub>, id: &str, computer: bool) {
        bot_in(hub, id, computer, &std::env::temp_dir());
    }

    fn bot_in(hub: &Arc<Hub>, id: &str, computer: bool, folder: &std::path::Path) {
        let cfg: BotConfig = serde_json::from_value(
            json!({"id": id, "name": id, "backend": "claude", "cwd": folder, "computer": computer}),
        )
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
    }

    /// Whether `id` may use the computer, and whether its chat says why not.
    fn stands(hub: &Hub, id: &str) -> (bool, bool) {
        let told = hub.store.last_of_kind(&Lane::main(id), EntryKind::Notice, 0);
        let told = told.is_some_and(|n| n.data["text"].as_str().unwrap().starts_with("Remote screen no longer stops"));
        (hub.store.bot(id).unwrap().unwrap().config.computer, told)
    }

    #[tokio::test]
    async fn remote_screen_turned_off_by_hand_turns_bots_off_once_and_tells_them() {
        let hub = hub();
        bot(&hub, "mika", true);
        bot(&hub, "ren", false);
        hub.screen.set_enabled(&hub.store, false).await.unwrap();
        assert!(run(&hub));
        assert_eq!(stands(&hub, "mika"), (false, true));
        assert_eq!(stands(&hub, "ren"), (false, false), "it had nothing to lose");
        hub.update_bot(&json!({"id": "mika", "computer": true})).unwrap();
        assert!(run(&hub));
        assert!(stands(&hub, "mika").0, "someone turned it on again: that stands");
    }

    #[tokio::test]
    async fn a_bot_whose_folder_is_gone_is_turned_off_too() {
        let hub = hub();
        bot_in(&hub, "mika", true, &std::env::temp_dir().join("codync-no-such-folder"));
        bot(&hub, "ren", true);
        hub.screen.set_enabled(&hub.store, false).await.unwrap();
        assert!(run(&hub));
        assert_eq!((stands(&hub, "mika"), stands(&hub, "ren")), ((false, true), (false, true)));
    }

    #[tokio::test]
    async fn remote_screen_on_or_never_chosen_changes_nothing() {
        let hub = hub();
        bot(&hub, "mika", true);
        assert!(run(&hub));
        hub.screen.set_enabled(&hub.store, false).await.unwrap();
        assert!(run(&hub));
        assert_eq!(stands(&hub, "mika"), (true, false), "turned off later, it only ends viewing");
    }
}
