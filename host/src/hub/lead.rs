//! Which bot is the computer's lead (`chat::lead`): one at most, picked by the user.

use super::{Hub, validate};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};

impl Hub {
    /// Makes `id` the computer's one lead in place of the one before (`chat::lead::set`): checked and saved in one
    /// transaction under one `emit_lock`, so two picks never leave two leads (or none), and a bot deleted or hidden
    /// meanwhile never leads. Each bot whose role changed is reconfigured under the same lock, so its next message
    /// tells it (`context::profile_update`) and a later pick's settings always reach it after this one's.
    pub(crate) fn make_lead(&self, id: &str) -> Result<()> {
        for bot in self.save_lead(id)? {
            self.emit_bot(&bot);
        }
        Ok(())
    }

    /// Sets `id`'s lead flag and clears every other live bot's, then reconfigures each changed bot; returns their ids.
    fn save_lead(&self, id: &str) -> Result<Vec<String>> {
        let _g = self.emit_lock.locked();
        let bots: Vec<BotConfig> = self.store.bots()?.into_iter().filter(|r| !r.deleted).map(|r| r.config).collect();
        let mut target = bots.iter().find(|b| b.id == id).cloned().ok_or_else(|| anyhow!("unknown bot"))?;
        if target.is_group() {
            bail!("a group can't be the lead");
        }
        target.lead = true;
        // Refuses a hidden bot.
        validate(&target)?;
        let changed: Vec<BotConfig> = bots
            .into_iter()
            .filter(|cfg| cfg.lead != (cfg.id == id))
            .map(|mut cfg| {
                cfg.lead = cfg.id == id;
                cfg
            })
            .collect();
        self.store.save_bots(&changed)?;
        Ok(changed
            .into_iter()
            .map(|cfg| {
                let bot = cfg.id.clone();
                let pause_epoch = self.pause.epoch(&bot);
                if let Err(error) = self.send_cmd(&bot, Cmd::Reconfigure { base: Box::new(cfg), pause_epoch }) {
                    tracing::warn!(bot, error = format!("{error:#}"), "couldn't tell a bot its lead role changed");
                }
                bot
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::remote::identity::Identity;
    use crate::store::Store;
    use serde_json::json;

    /// A lead change rewrites whole rows (the lead flag is one field): a pause saved before it must survive, in the
    /// store and at the gate, or picking a lead would unpause a bot and let it spend.
    #[test]
    fn a_lead_change_keeps_a_newer_pause() {
        let dir = std::env::temp_dir().join(format!("codync-lead-pause-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        for (id, lead) in [("a", true), ("b", false)] {
            let cfg: BotConfig = serde_json::from_value(json!({
                "id": id, "name": id, "backend": "claude", "cwd": dir.to_string_lossy(), "lead": lead,
            }))
            .unwrap();
            store.save_bot(&cfg).unwrap();
        }
        let hub = Hub::new(store, "lead-pause".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        // Pause "a" the way a pause does: the flag saved, then the gate closed.
        let mut paused = hub.store.bot("a").unwrap().unwrap().config;
        paused.paused = true;
        hub.store.save_bot(&paused).unwrap();
        hub.pause.block("a");
        assert!(hub.paused("a") && hub.pause.blocked("a"), "paused before the lead change");

        hub.make_lead("b").unwrap();

        assert!(hub.store.bot("a").unwrap().unwrap().config.paused, "the whole-row save kept the newer pause");
        assert!(hub.paused("a") && hub.pause.blocked("a"), "and the gate is still closed");
        assert!(!hub.store.bot("b").unwrap().unwrap().config.paused);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
