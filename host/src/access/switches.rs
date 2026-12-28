//! The two switches older apps show, as views of the table: a bot's Reachable by cloud assistants (one
//! `cloud:* → <bot> deny` row) and the computer's Cloud assistants (the cloud rows, put aside while off).

use super::{Kind, Level, Row, change, closed_to_cloud, load};
use crate::store::{BotConfig, Store};
use anyhow::Result;
use codync_network::rules::ANY;

/// The cloud rows an older app's Cloud assistants switch turned off, kept for when it turns them on again.
const ASIDE_KV: &str = "access_rules_aside";

/// The row an older app's Reachable by cloud assistants switch shows: `cloud:* → <bot> deny`.
fn bot_row(r: &Row, bot: &str) -> bool {
    r.from == "cloud:*" && r.to == bot && r.access == Level::Deny
}

/// Whether `bot`'s Reachable by cloud assistants shows on: no `cloud:* → <bot> deny` row.
pub fn open_to_cloud(rows: &[Row], bot: &BotConfig) -> bool {
    !closed_to_cloud(bot) && !rows.iter().any(|r| bot_row(r, &bot.id))
}

/// The bot editor's Reachable by cloud assistants switch: adds or removes `bot`'s one row, and nothing else (any
/// paired device may).
pub fn set_open_to_cloud(store: &Store, bot: &str, open: bool) -> Result<()> {
    change(store, |rows| {
        rows.retain(|r| !bot_row(r, bot));
        if !open {
            rows.push(Row::new("cloud:*", bot, Level::Deny));
        } else if let Some(mut aside) = aside(store) {
            // Opened while cloud assistants are off: the rows put aside don't close it again when they come back.
            aside.retain(|r| !bot_row(r, bot));
            store.kv_set(ASIDE_KV, &serde_json::to_string(&aside)?)?;
        }
        Ok(())
    })
}

/// The cloud rows put aside, while cloud assistants are off.
fn aside(store: &Store) -> Option<Vec<Row>> {
    store.kv_get(ASIDE_KV).and_then(|t| serde_json::from_str(&t).ok())
}

/// The bots whose Reachable by cloud assistants switch reads otherwise in `after` than in `before`.
pub fn switched(before: &[Row], after: &[Row]) -> Vec<String> {
    let closed = |rows: &[Row]| -> Vec<String> {
        rows.iter()
            .filter(|r| r.from == "cloud:*" && r.to != ANY && r.access == Level::Deny)
            .map(|r| r.to.clone())
            .collect()
    };
    let (was, now) = (closed(before), closed(after));
    let mut ids: Vec<String> =
        was.iter().filter(|b| !now.contains(b)).chain(now.iter().filter(|b| !was.contains(b))).cloned().collect();
    ids.dedup();
    ids
}

/// What older apps read as the Cloud assistants switch: a cloud row above deny.
pub fn assistants_on(store: &Store) -> bool {
    load(store).iter().any(|r| r.kind() == Kind::Cloud && r.access > Level::Deny)
}

/// The level turning cloud assistants on gives every assistant and bot (`cloud:* → *`).
pub(super) const ON: Level = Level::Auto;

/// An older app's Cloud assistants switch. Off puts the cloud rows aside and leaves `cloud:* → * deny`; on brings back
/// the rows put aside (and any the bots' switches added since), or `cloud:* → * auto` when none let anyone in.
pub fn set_assistants(store: &Store, on: bool) -> Result<()> {
    change(store, |rows| {
        let (cloud, rest): (Vec<Row>, Vec<Row>) = rows.drain(..).partition(|r| r.kind() == Kind::Cloud);
        *rows = rest;
        if on {
            let aside = aside(store).unwrap_or_default();
            let mut back: Vec<Row> = cloud.into_iter().filter(|r| !r.is_catch_all()).collect();
            let restored: Vec<Row> =
                aside.into_iter().filter(|a| !back.iter().any(|b| b.from == a.from && b.to == a.to)).collect();
            back.extend(restored);
            if !back.iter().any(|r| r.access > Level::Deny) {
                back.retain(|r| !r.is_catch_all());
                back.push(Row::new("cloud:*", ANY, ON));
            }
            rows.extend(back);
            store.kv_delete(ASIDE_KV)?;
        } else {
            if cloud.iter().any(|r| r.access > Level::Deny) {
                store.kv_set(ASIDE_KV, &serde_json::to_string(&cloud)?)?;
            }
            rows.extend(cloud.into_iter().filter(|r| r.access == Level::Deny && !r.is_catch_all()));
            rows.push(Row::new("cloud:*", ANY, Level::Deny));
        }
        Ok(())
    })
}

/// Out of the user's account: every cloud row above deny goes, and none waits aside, so the account this computer
/// joins next is asked again.
pub fn reset_cloud(store: &Store) -> Result<()> {
    store.kv_delete(ASIDE_KV)?;
    change(store, |rows| {
        rows.retain(|r| r.kind() != Kind::Cloud || r.access == Level::Deny);
        Ok(())
    })
}
