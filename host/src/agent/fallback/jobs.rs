//! The chain of a one-shot job (`chat::oneshot`: a bot's name, a call's title, dreaming, a side question): the same
//! steps, rests and reasons as the bot's own turn. A job holds nothing to hand over: every agent gets the whole
//! request, which is all there is to know, and starts it from the beginning.

use super::failed::Failing;
use super::{Reason, network, reason};
use crate::chat::oneshot::{JobEnded, JobModel};
use crate::hub::Hub;
use crate::store::{BotConfig, DreamModelRule, Fallback, Store, now_ms};
use anyhow::Result;
use std::collections::{BTreeMap, HashSet};

/// One agent a job can run on: the bot as it runs there, and on which model.
#[derive(Clone)]
struct Step {
    cfg: BotConfig,
    model: JobModel,
}

/// A job's agents, in order.
pub struct Jobs {
    steps: Vec<Step>,
    /// The same steps as a chain of the models they run, for what rests.
    chain: BotConfig,
    /// The bot's brake on background work near its usage limit holds this job (`usage::background_waits`).
    brake: bool,
}

/// This agent can't run the job as it must be run (its sandbox, or no mode careful enough): the next one is tried, and
/// nothing rests.
#[derive(Debug)]
pub struct Unfit(pub String);

impl std::fmt::Display for Unfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unfit {}

/// Why no agent could take a job now, with none of them tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waits {
    /// Every one rests.
    Rest,
    /// One that doesn't rest is near its usage limit, with the bot's brake for that on.
    NearLimit,
}

impl std::fmt::Display for Waits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Rest => "every agent of this bot is resting after a failure, such as a used-up limit",
            Self::NearLimit => "this bot's agents are near their usage limits",
        })
    }
}

impl std::error::Error for Waits {}

/// The agent a job was meant for, when another one answered it.
pub struct Left {
    pub from: BotConfig,
    /// Why, and when it comes back; none for one that couldn't run the job as it must be run.
    pub stopped: Option<(Reason, Option<i64>)>,
}

/// A job's answer: its text, the bot as it ran on the agent that gave it, and the first agent left for that one.
pub struct Answer {
    pub text: String,
    pub on: BotConfig,
    pub left: Option<Left>,
}

/// What a failed attempt says about its agent.
enum Move {
    /// It can't answer for this reason: it rests, and the next one goes on.
    Rests(Reason),
    /// It can't do this job; the next one may.
    Unfit,
}

impl Move {
    /// `None`: another agent wouldn't do better (the user's ceiling came, a card expired, the job itself is wrong).
    fn of(error: &anyhow::Error) -> Option<Self> {
        if error.downcast_ref::<Unfit>().is_some() {
            return Some(Self::Unfit);
        }
        if error.downcast_ref::<JobEnded>() == Some(&JobEnded::Exited) {
            return Some(Self::Rests(Reason::NotStarting));
        }
        reason::of(error).map(Self::Rests)
    }
}

impl Jobs {
    /// The bot's own chain, each agent on its cheapest model.
    pub fn of(cfg: &BotConfig) -> Self {
        let step = |s| Step { cfg: super::effective(cfg, s), model: JobModel::Cheapest };
        Self::new((0..super::steps(cfg)).map(step), false)
    }

    /// Dreaming's: the agent the user picked for it first (`dream_agent`, on its login and model, without Fast mode),
    /// then the bot's chain, each agent on the model `dream_model_rule` picks for it.
    pub fn dreaming(cfg: &BotConfig) -> Self {
        let picked = cfg
            .dream_agent
            .as_ref()
            .map(|agent| Step { cfg: BotConfig { fast_mode: false, ..super::on(cfg, agent) }, model: JobModel::AsSet });
        Self::new(picked.into_iter().chain((0..super::steps(cfg)).map(|s| dreams(super::effective(cfg, s)))), true)
    }

    fn new(steps: impl Iterator<Item = Step>, brake: bool) -> Self {
        let mut seen = HashSet::new();
        // Two steps on one login that only differed in a model the job doesn't run are one.
        let steps: Vec<Step> = steps.filter(|s| seen.insert(super::key_of(&s.runs()))).collect();
        let runs = steps.iter().map(|s| super::chain::own_step(&s.runs()));
        let chain = BotConfig { fallbacks: runs.skip(1).collect::<Vec<Fallback>>(), ..steps[0].runs() };
        Self { steps, chain, brake }
    }

    /// The bot with this job's agents as its chain, on the models they run.
    pub fn chain(&self) -> &BotConfig {
        &self.chain
    }

    /// The agent and model a run that starts now gets, or why it waits.
    pub fn ready(&self, hub: &Hub) -> Result<(BotConfig, JobModel), Waits> {
        self.pick(hub, now_ms(), &[]).map(|(_, step)| (step.cfg, step.model))
    }

    /// The first agent at `now` that isn't resting, near its limit under the brake, or `passed` over.
    fn pick(&self, hub: &Hub, now: i64, passed: &[String]) -> Result<(usize, Step), Waits> {
        let mut near = Vec::new();
        while let Some(at) =
            super::first_step(&hub.store, &self.chain, now, |key| passed.iter().chain(&near).any(|p: &String| p == key))
        {
            let step = self.at(&hub.store, at, now);
            let runs = step.runs();
            if !self.brake || !crate::usage::background_waits(hub, &runs) {
                return Ok((at, step));
            }
            near.push(super::key_of(&runs));
        }
        Err(if near.is_empty() { Waits::Rest } else { Waits::NearLimit })
    }

    /// Step `at` as it runs at `now`: a model whose own limit is used up gives way to the login's next one
    /// (`fallback::model_for`), as in the bot's own turn.
    fn at(&self, store: &Store, at: usize, now: i64) -> Step {
        let mut step = self.steps[at].clone();
        let model = super::model_for(store, &self.chain, at, now);
        if model.as_deref() != super::model(&self.chain, at) {
            step =
                Step { cfg: BotConfig { model, model_options: BTreeMap::new(), ..step.cfg }, model: JobModel::AsSet };
        }
        step
    }

    /// Runs `work` for one job, `attempt` on each agent in turn until one answers. An agent that fails for a reason
    /// that moves a turn on rests as it would there. When none answers, the error is the first agent's that the user
    /// needn't set up, else the first's; [`Waits`] when none was tried.
    pub async fn run<F>(
        &self,
        hub: &Hub,
        work: &'static str,
        attempt: impl Fn(BotConfig, JobModel) -> F,
    ) -> Result<Answer>
    where
        F: Future<Output = Result<String>>,
    {
        let mut passed: Vec<String> = Vec::new();
        let mut errors: Vec<anyhow::Error> = Vec::new();
        let mut left = None;
        loop {
            let now = now_ms();
            let (at, step) = match self.pick(hub, now, &passed) {
                Ok(next) => next,
                Err(_) if !errors.is_empty() => {
                    if self.steps.len() > 1 {
                        crate::analytics::job_fell_back(hub, work, &self.chain.backend, None);
                    }
                    let shown = errors.iter().position(|e| !reason::needs_setup(e)).unwrap_or(0);
                    return Err(errors.swap_remove(shown));
                }
                Err(waits) => return Err(waits.into()),
            };
            if at > 0 && left.is_none() {
                left = Some(self.head_left(hub, now));
            }
            let error = match attempt(step.cfg.clone(), step.model).await {
                Ok(text) => {
                    if left.is_some() {
                        crate::analytics::job_fell_back(hub, work, &self.chain.backend, Some(&step.cfg.backend));
                    }
                    return Ok(Answer { text, on: step.cfg, left });
                }
                Err(error) => error,
            };
            let on = step.runs();
            let (key, stopped) = match Move::of(&error) {
                None => return Err(error),
                Some(Move::Unfit) => (super::key_of(&on), None),
                // With the computer offline every agent fails the same way, and none of them is to blame.
                Some(Move::Rests(reason)) if reason.may_be_network() && !network::online().await => return Err(error),
                Some(Move::Rests(reason)) => {
                    let failing = Failing { hub, chain: &self.chain, on: &on };
                    let (key, rest) = failing.rest(reason, &error, now_ms(), |k| passed.iter().any(|p| p == k));
                    (key, Some((reason, rest.map(|r| r.until))))
                }
            };
            tracing::info!(bot = %on.id, work, agent = %on.backend, error = format!("{error:#}"), "a job moves on");
            left.get_or_insert(Left { from: step.cfg, stopped });
            passed.push(key);
            errors.push(error);
        }
    }

    /// The agent heading the chain, passed over before anything ran: it rests, or is near its limit.
    fn head_left(&self, hub: &Hub, now: i64) -> Left {
        let rest = super::step_rest(&hub.store, &self.chain, 0, now);
        Left { from: self.steps[0].cfg.clone(), stopped: rest.map(|r| (r.reason, Some(r.until))) }
    }
}

impl Step {
    /// The bot on the model this step's job really runs: the agent's cheapest where it has one.
    fn runs(&self) -> BotConfig {
        let agent = codync_agent::backends::agent_id(&self.cfg.backend);
        match codync_agent::models_chain::cheapest_model(agent).filter(|_| self.model == JobModel::Cheapest) {
            Some(model) => BotConfig { model: Some(model.into()), ..self.cfg.clone() },
            None => self.cfg.clone(),
        }
    }
}

/// Dreaming on `cfg`, a step of the bot's chain: on the model `dream_model_rule` picks for that agent.
fn dreams(cfg: BotConfig) -> Step {
    let picked = cfg.dream_models.get(codync_agent::backends::agent_id(&cfg.backend)).cloned();
    match (cfg.dream_model_rule, picked) {
        (DreamModelRule::Same, _) => Step { cfg, model: JobModel::AsSet },
        (DreamModelRule::PerAgent, Some(model)) => Step {
            cfg: BotConfig { model: Some(model), model_options: BTreeMap::new(), ..cfg },
            model: JobModel::AsSet,
        },
        (DreamModelRule::Cheapest | DreamModelRule::PerAgent, _) => Step { cfg, model: JobModel::Cheapest },
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::agent::fallback::rest;
    use serde_json::json;

    /// A bot whose own agent is out of usage in background jobs while its fallback answers them with `says`, and the
    /// names the two (`relay_agent.py`) log under in [`background`].
    pub(crate) fn limited(id: &str, says: &str) -> (BotConfig, [String; 2]) {
        crate::agent::init_runtime();
        let names = ["own", "next"].map(|name| format!("{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(background()).expect("the background jobs' folder");
        std::fs::write(background().join(format!("{}.limit", names[0])), "").expect("write the flag file");
        std::fs::write(background().join(format!("{}.says", names[1])), says).expect("write the flag file");
        let agent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/relay_agent.py");
        let command = |name: &str| format!("{} {name}", codync_agent::shell::python(&agent));
        let cfg = serde_json::from_value(json!({
            "id": id, "name": "B", "backend": "custom", "cwd": std::env::temp_dir(), "notify": false,
            "command": command(&names[0]), "fallbacks": [{"backend": "codex", "command": command(&names[1])}],
        }));
        (cfg.expect("a bot"), names)
    }

    pub(crate) fn background() -> std::path::PathBuf {
        crate::service::data_dir().join("background")
    }

    /// How many prompts agent `name` got.
    pub(crate) fn asked(name: &str) -> usize {
        let log = std::fs::read_to_string(background().join(format!("{name}.jsonl"))).unwrap_or_default();
        log.matches("session/prompt").count()
    }

    fn bot(value: &serde_json::Value) -> BotConfig {
        let mut bot = json!({"id": "b", "name": "B", "backend": "claude", "model": "opus"});
        for (key, value) in value.as_object().expect("settings") {
            bot[key] = value.clone();
        }
        serde_json::from_value(bot).expect("a bot")
    }

    fn runs(jobs: &Jobs) -> Vec<(&str, Option<&str>, JobModel)> {
        jobs.steps.iter().map(|s| (s.cfg.backend.as_str(), s.cfg.model.as_deref(), s.model)).collect()
    }

    #[test]
    fn dreaming_picks_each_agents_model_by_the_rule_with_the_picked_agent_first() {
        use JobModel::{AsSet, Cheapest};
        let fallbacks = json!([{"backend": "codex", "model": "gpt-6"}]);
        let cheapest = bot(&json!({"fallbacks": fallbacks}));
        assert_eq!(
            runs(&Jobs::dreaming(&cheapest)),
            [("claude", Some("opus"), Cheapest), ("codex", Some("gpt-6"), Cheapest)]
        );
        let same = bot(&json!({"fallbacks": fallbacks, "dreamModelRule": "same", "modelOptions": {"effort": "high"}}));
        let jobs = Jobs::dreaming(&same);
        assert_eq!(runs(&jobs), [("claude", Some("opus"), AsSet), ("codex", Some("gpt-6"), AsSet)]);
        assert_eq!(jobs.steps[0].cfg.model_options.len(), 1, "with the bot's own options");
        let rule =
            json!({"fallbacks": fallbacks, "dreamModelRule": "perAgent", "dreamModels": {"codex": "gpt-6-luna"}});
        assert_eq!(
            runs(&Jobs::dreaming(&bot(&rule))),
            [("claude", Some("opus"), Cheapest), ("codex", Some("gpt-6-luna"), AsSet)],
            "none picked for Claude: its cheapest; Codex's own pick"
        );
        let mut picked = rule;
        picked["dreamAgent"] = json!({"backend": "gemini", "model": "flash"});
        picked["fastMode"] = true.into();
        let jobs = Jobs::dreaming(&bot(&picked));
        assert_eq!(
            runs(&jobs),
            [
                ("gemini", Some("flash"), AsSet),
                ("claude", Some("opus"), Cheapest),
                ("codex", Some("gpt-6-luna"), AsSet)
            ]
        );
        assert!(!jobs.steps[0].cfg.fast_mode, "the picked agent runs without Fast mode");
    }

    #[test]
    fn two_models_of_one_login_are_one_step_of_a_job_on_its_cheapest() {
        let cfg = bot(&json!({"fallbacks": [{"backend": "claude", "model": "sonnet"}, {"backend": "codex"}]}));
        assert_eq!(runs(&Jobs::of(&cfg)).len(), 2, "Haiku once, then Codex");
    }

    #[test]
    fn a_job_starts_on_the_first_agent_that_isnt_resting_and_waits_only_when_all_are() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = bot(&json!({"fallbacks": [{"backend": "codex"}], "dreamModelRule": "same"}));
        let jobs = Jobs::dreaming(&cfg);
        let ready = || jobs.ready(&hub).map(|(cfg, _)| (cfg.backend, cfg.model));
        let (now, soon) = (now_ms(), Some(now_ms() + 3_600_000));
        assert_eq!(ready(), Ok(("claude".into(), Some("opus".into()))));
        let opus = rest::model_key("claude", Some("opus"));
        rest::record_model(&hub.store, "claude", &opus, Reason::UsageLimit, now, soon);
        let (agent, model) = ready().expect("Opus's own limit doesn't hold the login");
        assert!(agent == "claude" && model.as_deref() != Some("opus"), "the next model there: {model:?}");
        rest::record(&hub.store, "claude", Reason::UsageLimit, now, soon);
        assert_eq!(ready(), Ok(("codex".into(), None)));
        rest::record(&hub.store, "codex", Reason::UsageLimit, now, soon);
        assert_eq!(ready(), Err(Waits::Rest));
    }

    /// The first agent rests as after a turn, so the next job doesn't ask it again.
    #[tokio::test]
    async fn an_agent_a_job_found_out_of_usage_rests_for_the_next_one() {
        let hub = crate::chat::calls::context::tests::hub();
        let (cfg, [own, next]) = limited("job-rests", "Done.");
        for _ in 0..2 {
            let jobs = Jobs::of(&cfg);
            let answer =
                crate::chat::oneshot::one_shot(&hub, &jobs, "name", "Name it.", "hello").await.expect("answered");
            assert_eq!((answer.text.as_str(), answer.on.backend.as_str()), ("Done.", "codex"));
            let (reason, _) = answer.left.and_then(|left| left.stopped).expect("it says why it left the first");
            assert_eq!(reason, Reason::UsageLimit);
        }
        assert_eq!((asked(&own), asked(&next)), (1, 2));
    }
}
