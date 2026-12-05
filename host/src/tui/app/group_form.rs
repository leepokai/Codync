//! The new/edit group chat form.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;

use super::{After, App, Bot, Editor, GroupField, GroupForm, Overlay};

impl App {
    pub(super) fn new_group(&mut self) {
        self.overlays.push(Overlay::Group(GroupForm {
            group_id: None,
            name: Editor::default(),
            about: Editor::default(),
            members: vec![],
            limits: std::collections::BTreeMap::new(),
            field: GroupField::Bots,
            cursor: 0,
            error: None,
            saving: false,
        }));
    }

    /// Bots a group can hold: the roster's agents, plus hidden ones already in it.
    pub fn group_candidates(&self, members: &[String]) -> Vec<&Bot> {
        let mut v: Vec<&Bot> = self.roster().into_iter().filter(|b| !b.group).collect();
        v.extend(self.bots.values().filter(|b| b.hidden && !b.group && members.contains(&b.id)));
        v
    }

    /// "Alice, Bob" when no name is typed.
    pub fn group_default_name(&self, members: &[String]) -> String {
        let names: Vec<&str> = members.iter().filter_map(|m| self.bots.get(m)).map(|b| b.name.as_str()).collect();
        names.join(", ")
    }

    pub(super) fn group_key(&mut self, mut g: GroupForm, k: KeyEvent) -> Option<Overlay> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let n = self.group_candidates(&g.members).len();
        match k.code {
            KeyCode::Esc => return None,
            KeyCode::Enter => self.save_group(&mut g),
            KeyCode::Char('s') if ctrl => self.save_group(&mut g),
            KeyCode::Tab => g.field = g.step(1),
            KeyCode::BackTab => g.field = g.step(-1),
            KeyCode::Down if g.field != GroupField::Bots => g.field = g.step(1),
            KeyCode::Down => g.cursor = (g.cursor + 1).min(n.saturating_sub(1)),
            KeyCode::Up if g.field == GroupField::Name => {}
            KeyCode::Up if g.field != GroupField::Bots || g.cursor == 0 => g.field = g.step(-1),
            KeyCode::Up => g.cursor -= 1,
            // A limit: space on or off, ←→ its number while it's on.
            KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right if matches!(g.field, GroupField::Limit(_)) => {
                let GroupField::Limit(key) = g.field else { unreachable!("matched above") };
                if let Some(l) = g.limits.get_mut(&key) {
                    *l = match (k.code, l.on) {
                        (KeyCode::Char(' '), _) => crate::store::Limit { on: !l.on, ..*l },
                        (code, true) => super::stepped(key.scale(), *l, if code == KeyCode::Left { -1 } else { 1 }),
                        (_, false) => *l,
                    };
                }
            }
            KeyCode::Char(' ') if g.field == GroupField::Bots => {
                let id = self.group_candidates(&g.members).get(g.cursor).map(|b| b.id.clone());
                if let Some(id) = id {
                    g.error = None;
                    if let Some(i) = g.members.iter().position(|m| *m == id) {
                        g.members.remove(i);
                    } else {
                        g.members.push(id);
                    }
                }
            }
            _ if g.field == GroupField::Name => {
                g.name.key(k);
            }
            _ if g.field == GroupField::About => {
                g.about.key(k);
            }
            _ => {}
        }
        Some(Overlay::Group(g))
    }

    fn save_group(&mut self, g: &mut GroupForm) {
        if g.saving {
            return;
        }
        if g.members.is_empty() {
            g.error = Some("Pick at least one bot.".into());
            return;
        }
        let typed = g.name.text.trim();
        let name = if typed.is_empty() { self.group_default_name(&g.members) } else { typed.to_owned() };
        let mut body = json!({"name": name, "members": g.members, "description": g.about.text.trim()});
        g.saving = true;
        g.error = None;
        if let Some(id) = &g.group_id {
            body["id"] = id.clone().into();
            if !g.limits.is_empty() {
                body["limits"] = json!(g.limits);
            }
            self.call("updateBot", body, After::Saved);
        } else {
            body["id"] = "".into();
            body["kind"] = "group".into();
            self.call("createBot", body, After::Saved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_app;
    use super::*;

    #[test]
    fn a_new_group_has_no_about_and_an_edited_one_keeps_it() {
        let mut app = test_app();
        app.bots.insert("a".into(), Bot::parse(&json!({"id": "a", "name": "Ada"})).expect("a bot"));
        app.new_group();
        let Some(Overlay::Group(mut g)) = app.overlays.pop() else { panic!("the group form opens") };
        let mut fields = vec![];
        for code in [KeyCode::Tab, KeyCode::Tab, KeyCode::BackTab, KeyCode::Down, KeyCode::Up] {
            let Some(Overlay::Group(next)) = app.group_key(g, KeyEvent::from(code)) else { panic!("stays open") };
            g = next;
            fields.push(g.field);
        }
        let (n, b) = (GroupField::Name, GroupField::Bots);
        assert_eq!(fields, [n, b, n, b, n], "creating skips About");
        let Some(Overlay::Group(g)) = app.group_key(g, KeyEvent::from(KeyCode::Char('x'))) else { panic!("stays") };
        assert_eq!(g.name.text, "x");
        let group = json!({"id": "g", "kind": "group", "name": "Team", "members": ["a"]});
        app.bots.insert("g".into(), Bot::parse(&group).expect("a group"));
        app.selected = Some("g".into());
        app.edit_bot();
        let Some(Overlay::Group(mut g)) = app.overlays.pop() else { panic!("the group editor opens") };
        let mut fields = vec![];
        for _ in 0..3 {
            let Some(Overlay::Group(next)) = app.group_key(g, KeyEvent::from(KeyCode::Tab)) else { panic!("stays") };
            g = next;
            fields.push(g.field);
        }
        assert_eq!(fields, [GroupField::About, b, n]);
    }

    #[test]
    fn an_edited_groups_limits_turn_on_and_step_within_their_scale() {
        let mut app = test_app();
        let limits = json!({"groupRounds": {"on": false, "at": 3}, "groupReplies": {"on": false, "at": 10}, "waitingTasks": {"on": false, "at": 20}});
        let group = json!({"id": "g", "kind": "group", "name": "Team", "members": [], "limits": limits});
        app.bots.insert("g".into(), Bot::parse(&group).expect("a group"));
        app.selected = Some("g".into());
        app.edit_bot();
        let Some(Overlay::Group(mut g)) = app.overlays.pop() else { panic!("the group editor opens") };
        let rounds = GroupField::Limit(crate::store::LimitKey::GroupRounds);
        assert_eq!(
            g.fields(),
            [
                GroupField::Name,
                GroupField::About,
                rounds,
                GroupField::Limit(crate::store::LimitKey::GroupReplies),
                GroupField::Bots
            ],
            "only a group's own limits"
        );
        g.field = rounds;
        let mut press = |g, code| match app.group_key(g, KeyEvent::from(code)) {
            Some(Overlay::Group(g)) => g,
            _ => panic!("stays open"),
        };
        let g = press(g, KeyCode::Right);
        assert!(!g.limits[&crate::store::LimitKey::GroupRounds].on, "off, the arrows leave it alone");
        let g = press(g, KeyCode::Char(' '));
        let g = (0..20).fold(g, |g, _| press(g, KeyCode::Right));
        assert_eq!(
            g.limits[&crate::store::LimitKey::GroupRounds],
            crate::store::Limit { on: true, at: 10 },
            "stops at the top"
        );
    }
}
