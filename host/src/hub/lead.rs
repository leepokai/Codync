//! Which bot is the computer's lead (`chat::lead`): one at most, picked by the user, who may also have none.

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
        let changed = {
            let _g = self.emit_lock.locked();
            self.save_lead(id)?
        };
        self.emit_roles(&changed);
        Ok(())
    }

    /// Makes `id` an ordinary bot again, leaving the computer without a lead (`chat::lead::remove`). Only `id` gives
    /// the role up: when another app just made a different bot the lead, that pick stays.
    pub(crate) fn remove_lead(&self, id: &str) -> Result<()> {
        let changed = {
            let _g = self.emit_lock.locked();
            let mut cfg = self.live_bots()?.into_iter().find(|b| b.id == id).ok_or_else(|| anyhow!("unknown bot"))?;
            if !cfg.lead {
                return Ok(());
            }
            cfg.lead = false;
            self.save_roles(vec![cfg])?
        };
        self.emit_roles(&changed);
        Ok(())
    }

    fn emit_roles(&self, changed: &[String]) {
        for bot in changed {
            self.emit_bot(bot);
        }
    }

    fn live_bots(&self) -> Result<Vec<BotConfig>> {
        Ok(self.store.bots()?.into_iter().filter(|r| !r.deleted).map(|r| r.config).collect())
    }

    /// Sets `id`'s lead flag and clears every other live bot's; returns the bots that changed. Under `emit_lock`.
    fn save_lead(&self, id: &str) -> Result<Vec<String>> {
        let bots = self.live_bots()?;
        let mut target = bots.iter().find(|b| b.id == id).cloned().ok_or_else(|| anyhow!("unknown bot"))?;
        if target.is_group() {
            bail!("a group can't be the lead");
        }
        target.lead = true;
        // Refuses a hidden bot.
        validate(&target)?;
        let changed = bots
            .into_iter()
            .filter(|cfg| cfg.lead != (cfg.id == id))
            .map(|mut cfg| {
                cfg.lead = cfg.id == id;
                cfg
            })
            .collect();
        self.save_roles(changed)
    }

    /// Saves the bots whose role `changed` and tells each its new one; returns their ids. Under `emit_lock`.
    fn save_roles(&self, changed: Vec<BotConfig>) -> Result<Vec<String>> {
        self.store.save_bots(&changed)?;
        Ok(changed
            .into_iter()
            .map(|cfg| {
                let bot = cfg.id.clone();
                if let Err(error) = self.send_cmd(&bot, Cmd::Reconfigure(Box::new(cfg))) {
                    tracing::warn!(bot, error = format!("{error:#}"), "couldn't tell a bot its lead role changed");
                }
                bot
            })
            .collect())
    }
}
