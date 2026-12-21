//! Whether dreaming waits for the agent it runs on to rest (`agent::fallback::rest`), as the bot's own turn would.

use crate::agent::fallback;
use crate::chat::oneshot::JobModel;
use crate::store::{BotConfig, Store};

/// Whether a dreaming run on `job` waits at `now`: its login rests (a turn found it at its limit), or the model it runs
/// on rests there with no next model of its family free. A model that rests alone (Claude's weekly Opus limit) gives
/// way to the next one (`fallback::model_for`), as the bot's own turn does: `job` then runs on that. Claude's cheapest
/// job runs on Haiku, which only its login's rest holds back.
pub(super) fn rests(store: &Store, job: &mut BotConfig, model: JobModel, now: i64) -> bool {
    let haiku = model == JobModel::Cheapest && codync_agent::backends::agent_id(&job.backend) == "claude";
    if haiku {
        return fallback::rest::get(store, &fallback::login::of(job), now).is_some();
    }
    if fallback::step_rest(store, job, 0, now).is_some() {
        return true;
    }
    let next = fallback::model_for(store, job, 0, now);
    if next != job.model {
        job.model = next;
        job.model_options.clear();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::rests;
    use crate::agent::fallback::{Reason, login, rest};
    use crate::chat::oneshot::JobModel;
    use crate::store::{BotConfig, Store};
    use serde_json::json;

    #[test]
    fn a_resting_login_waits_and_a_resting_model_gives_way_to_the_next() {
        let dir = std::env::temp_dir().join(format!("codync-dream-rest-unit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let store = Store::open(&dir.join("t.db")).expect("store");
        let bot = |model: &str| -> BotConfig {
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": dir, "model": model}))
                .expect("bot")
        };
        let now = crate::store::now_ms();
        let mut job = bot("opus");
        assert!(!rests(&store, &mut job, JobModel::AsSet, now), "nothing rests");
        assert_eq!(job.model.as_deref(), Some("opus"));

        let login = login::of(&job);
        rest::record_model(
            &store,
            &login,
            &rest::model_key("claude", Some("opus")),
            Reason::UsageLimit,
            now,
            Some(now + 86_400_000),
        );
        assert!(!rests(&store, &mut job, JobModel::AsSet, now), "Opus's own limit doesn't hold the login");
        assert_ne!(job.model.as_deref(), Some("opus"), "it runs on the next model, as a turn would");

        rest::record(&store, &login, Reason::UsageLimit, now, Some(now + 3_600_000));
        assert!(rests(&store, &mut bot("opus"), JobModel::AsSet, now), "the login rests");
        assert!(rests(&store, &mut bot("opus"), JobModel::Cheapest, now), "Haiku is on that login too");
        std::fs::remove_dir_all(dir).ok();
    }
}
