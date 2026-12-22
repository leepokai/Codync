//! *Compact while idle*'s time and size in the bot form, below its switch while it is on: the recommended ones, which the
//! host names with the reason ([`Advice`]), the few a menu lists, or a number typed.

use codync_mem::compaction::Sizes;
use serde_json::Value;

use super::{AgentSwitch, Form, Scope, cycle};
use crate::agent::idle_compaction::Advice;

/// Which of the two a field edits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdlePart {
    /// How long the chat is idle first, in minutes.
    Time,
    /// From what size on, in tokens.
    Size,
}

/// The two as a bot, or its form, has them.
#[derive(Clone, Debug)]
pub struct IdleChoices {
    pub advice: Advice,
    time: Choice,
    size: Choice,
}

/// The user's own value, `None` for the recommended one, and the digits typed since it was last stepped.
#[derive(Clone, Debug, Default)]
struct Choice {
    own: Option<u64>,
    typed: String,
}

impl IdleChoices {
    /// Bot `v`'s; `None` from a host without them, or where the bot has no such switch.
    pub(super) fn parse(v: &Value) -> Option<Self> {
        let advice = serde_json::from_value(v["idleCompactionAdvice"].clone()).ok()?;
        let choice = |key: &str| Choice { own: v[key].as_u64(), typed: String::new() };
        Some(Self { advice, time: choice("idleCompactionAfter"), size: choice("idleCompactionSize") })
    }

    /// The user's own `part`; `None`: the recommended one.
    pub fn own(&self, part: IdlePart) -> Option<u64> {
        match part {
            IdlePart::Time => self.time.own,
            IdlePart::Size => self.size.own,
        }
    }

    fn choice_mut(&mut self, part: IdlePart) -> &mut Choice {
        match part {
            IdlePart::Time => &mut self.time,
            IdlePart::Size => &mut self.size,
        }
    }

    /// `part` one step on: the recommended one, then the listed ones, with a value of the user's own in its place among
    /// them.
    fn step(&mut self, part: IdlePart, sizes: Option<&Sizes>, d: isize) {
        let listed: Vec<u64> = match part {
            IdlePart::Time => self.advice.minutes.presets.iter().copied().map(u64::from).collect(),
            IdlePart::Size => sizes.map(|s| s.presets.clone()).unwrap_or_default(),
        };
        let now = self.own(part);
        let mut choices: Vec<Option<u64>> = std::iter::once(None).chain(listed.into_iter().map(Some)).collect();
        if !choices.contains(&now) {
            choices.insert(choices.partition_point(|c| *c < now), now);
        }
        let at = choices.iter().position(|c| *c == now).unwrap_or(0);
        *self.choice_mut(part) = Choice { own: choices[cycle(at, d, choices.len())], typed: String::new() };
    }

    /// A digit typed into `part` (minutes, or thousands of tokens), or Backspace (`None`).
    fn type_digit(&mut self, part: IdlePart, digit: Option<char>) {
        let choice = self.choice_mut(part);
        match digit {
            Some(c) if choice.typed.len() < 4 => choice.typed.push(c),
            Some(_) => return,
            None => {
                choice.typed.pop();
            }
        }
        if let Ok(n) = choice.typed.parse::<u64>() {
            choice.own = Some(if part == IdlePart::Time { n } else { n * 1000 });
        }
    }

    /// `part` as saved: a value of the user's own held to what the host takes.
    fn saved(&self, part: IdlePart, sizes: Option<&Sizes>) -> Option<u64> {
        let own = self.own(part)?;
        Some(match part {
            IdlePart::Time => own.clamp(self.advice.minutes.min.into(), self.advice.minutes.max.into()),
            IdlePart::Size => sizes.map_or(own, |s| s.fit(own)),
        })
    }
}

impl Form {
    /// *Compact while idle*'s time and size, where they show: while it is on.
    pub fn idle_choices(&self) -> Option<&IdleChoices> {
        self.idle_choices.as_ref().filter(|_| self.idle_compaction.and_then(AgentSwitch::on) == Some(true))
    }

    pub(super) fn step_idle(&mut self, part: IdlePart, d: isize) {
        let sizes = self.sizes(Scope::Chat).cloned();
        if let Some(choices) = &mut self.idle_choices {
            choices.step(part, sizes.as_ref(), d);
        }
    }

    /// A digit or Backspace (`None`) on `part`; a size waits for the window it is held to.
    pub(super) fn type_idle(&mut self, part: IdlePart, digit: Option<char>) {
        if part == IdlePart::Size && self.sizes(Scope::Chat).is_none() {
            return;
        }
        if let Some(choices) = &mut self.idle_choices {
            choices.type_digit(part, digit);
        }
    }

    pub(super) fn idle_saved(&self, part: IdlePart) -> Option<u64> {
        self.idle_choices.as_ref()?.saved(part, self.sizes(Scope::Chat))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{App, Bot, FIELDS, Field, Overlay, test_app};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::json;

    const TIME: Field = Field::Idle(IdlePart::Time);
    const SIZE: Field = Field::Idle(IdlePart::Size);

    /// The form of a bot with `fields`, on Codex's cache: sure for half an hour, surely gone after a day.
    fn form(app: &mut App, fields: Value) -> Box<Form> {
        let mut bot = json!({"id": "b", "backend": "codex", "compaction": "off", "idleCompaction": true,
            "compactionTokens": {"min": 50_000, "max": 260_000, "step": 10_000, "presets": [100_000, 200_000]},
            "idleCompactionAdvice": {
                "time": {"text": "25 minutes", "reason": "Kept for 30", "past": [{"minutes": 31, "note": "Maybe"}]},
                "size": {"tokens": 100_000, "reason": "Pays off", "under": {"tokens": 100_000, "note": "Too small"}},
                "minutes": {"min": 5, "max": 1440, "presets": [30, 60, 120]}}});
        let Value::Object(fields) = fields else { panic!("fields") };
        bot.as_object_mut().expect("a bot").extend(fields);
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(form)) = app.overlays.pop() else { panic!("the editor opens") };
        form
    }

    /// Presses `keys` on `field`.
    fn press(app: &mut App, mut form: Box<Form>, field: Field, keys: &[KeyCode]) -> Box<Form> {
        form.field = FIELDS.iter().position(|f| *f == field).expect("the field");
        for key in keys {
            let Some(Overlay::Form(next)) = app.form_key(form, KeyEvent::from(*key)) else {
                panic!("the editor stays")
            };
            form = next;
        }
        form
    }

    #[tokio::test]
    async fn they_show_below_the_switch_while_it_is_on_and_only_where_the_host_has_them() {
        let mut app = test_app();
        let shown = |app: &App, f: &Form| [TIME, SIZE].map(|field| app.field_shown(f, field));
        let f = form(&mut app, json!({}));
        assert_eq!(shown(&app, &f), [true; 2]);
        let f = press(&mut app, f, Field::IdleCompaction, &[KeyCode::Char(' ')]);
        assert_eq!(shown(&app, &f), [false; 2], "turned off here, before it is saved");
        let f = form(&mut app, json!({"idleCompactionFrom": "agent"}));
        assert_eq!(shown(&app, &f), [true; 2], "on by the agent's own settings, still at the user's time and size");
        let f = form(&mut app, json!({"idleCompactionAdvice": null}));
        assert_eq!(shown(&app, &f), [false; 2], "a host without them");
    }

    #[tokio::test]
    async fn the_arrows_step_from_the_recommended_one_through_the_listed_ones_and_back() {
        let mut app = test_app();
        let f = form(&mut app, json!({}));
        assert_eq!(f.changes(), json!({}), "the recommended ones, as opened");
        let f = press(&mut app, f, TIME, &[KeyCode::Right, KeyCode::Right]);
        let f = press(&mut app, f, SIZE, &[KeyCode::Left]);
        assert_eq!(f.changes(), json!({"idleCompactionAfter": 60, "idleCompactionSize": 200_000}));

        let f = form(&mut app, json!({"idleCompactionAfter": 45, "idleCompactionSize": 130_000}));
        let f = press(&mut app, f, TIME, &[KeyCode::Right]);
        let f = press(&mut app, f, SIZE, &[KeyCode::Left]);
        assert_eq!(f.changes(), json!({"idleCompactionAfter": 60, "idleCompactionSize": 100_000}), "from its place");
        let f = press(&mut app, f, TIME, &[KeyCode::Left, KeyCode::Left]);
        let f = press(&mut app, f, SIZE, &[KeyCode::Left]);
        assert_eq!(f.changes(), json!({"idleCompactionAfter": null, "idleCompactionSize": null}), "recommended again");
    }

    #[tokio::test]
    async fn a_typed_one_is_held_to_what_the_host_takes_and_a_size_waits_for_the_window() {
        let mut app = test_app();
        let typed = |digits: &str| digits.chars().map(KeyCode::Char).collect::<Vec<_>>();
        let f = form(&mut app, json!({}));
        let f = press(&mut app, f, TIME, &typed("45"));
        let f = press(&mut app, f, SIZE, &typed("84"));
        assert_eq!(f.changes(), json!({"idleCompactionAfter": 45, "idleCompactionSize": 80_000}));
        let f = press(&mut app, f, TIME, &[KeyCode::Backspace]);
        let f = press(&mut app, f, SIZE, &typed("0"));
        assert_eq!(
            f.changes(),
            json!({"idleCompactionAfter": 5, "idleCompactionSize": 260_000}),
            "the closest it takes"
        );

        let f = form(&mut app, json!({"compactionTokens": null}));
        let f = press(&mut app, f, SIZE, &typed("84"));
        assert_eq!(f.changes(), json!({}));
    }
}
