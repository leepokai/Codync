//! The new/edit group chat & Shared Space form.

use crate::store::RemoteMember;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;
use std::collections::HashSet;

use super::{After, App, Bot, Editor, GroupField, GroupForm, Overlay};

/// One selectable bot in the group/shared-space picker: either a local bot or a remote bot on
/// another computer in `codync-network`.
pub enum GroupCandidate<'a> {
    Local(&'a Bot),
    Remote { member: RemoteMember, online: bool },
}

impl App {
    pub(super) fn new_group(&mut self) {
        self.overlays.push(Overlay::Group(GroupForm {
            group_id: None,
            name: Editor::default(),
            about: Editor::default(),
            members: vec![],
            remote_members: vec![],
            limits: std::collections::BTreeMap::new(),
            field: GroupField::Bots,
            cursor: 0,
            error: None,
            saving: false,
        }));
    }

    /// Bots a group or Shared Space can hold: this computer's agents (plus hidden ones already in
    /// it), followed by offered Codync bots on peer computers in `codync-network`.
    pub fn group_candidates(&self, members: &[String], remote_members: &[RemoteMember]) -> Vec<GroupCandidate<'_>> {
        let mut v: Vec<GroupCandidate<'_>> =
            self.roster().into_iter().filter(|b| !b.group).map(GroupCandidate::Local).collect();
        v.extend(
            self.bots.values().filter(|b| b.hidden && !b.group && members.contains(&b.id)).map(GroupCandidate::Local),
        );
        // An older host has no shared spaces. Offering remote bots here would save a local group and drop them.
        if !self.shared_spaces {
            return v;
        }
        let mut seen = HashSet::new();
        if let Some(networks) = self.network["networks"].as_array() {
            let several = networks.len() > 1;
            for net in networks {
                let net_name = net["name"].as_str().unwrap_or_default();
                let Some(computers) = net["computers"].as_array() else { continue };
                for comp in computers {
                    if comp["me"] == true {
                        continue;
                    }
                    let computer = comp["name"].as_str().unwrap_or_default();
                    let online = comp["online"] == true;
                    let Some(agents) = comp["agents"].as_array() else { continue };
                    for agent in agents {
                        let kind = agent["kind"].as_str().unwrap_or("codync");
                        if kind != "codync" {
                            continue;
                        }
                        let Some(id) = agent["id"].as_str() else { continue };
                        let address = agent["address"].as_str().map_or_else(
                            || {
                                if several && !net_name.is_empty() {
                                    format!("{id}@{computer}.{net_name}")
                                } else {
                                    format!("{id}@{computer}")
                                }
                            },
                            str::to_owned,
                        );
                        if !seen.insert(address.to_ascii_lowercase()) {
                            continue;
                        }
                        let (def_color, def_shape) = RemoteMember::avatar_for(&address);
                        let member = RemoteMember {
                            address,
                            name: agent["name"].as_str().unwrap_or(id).to_owned(),
                            computer: computer.to_owned(),
                            avatar_color: agent["avatarColor"].as_str().map_or(def_color, str::to_owned),
                            avatar_shape: agent["avatarShape"].as_str().map_or(def_shape, str::to_owned),
                        };
                        v.push(GroupCandidate::Remote { member, online });
                    }
                }
            }
        }
        // Keep already-selected remote members even if their peer computer is offline or unseen right now.
        for existing in remote_members {
            if seen.insert(existing.address.to_ascii_lowercase()) {
                v.push(GroupCandidate::Remote { member: existing.clone(), online: false });
            }
        }
        v
    }

    /// "Alice, Bob" when no name is typed.
    pub fn group_default_name(&self, members: &[String], remote_members: &[RemoteMember]) -> String {
        let names: Vec<&str> = members
            .iter()
            .filter_map(|m| self.bots.get(m))
            .map(|b| b.name.as_str())
            .chain(remote_members.iter().map(|m| m.name.as_str()))
            .collect();
        names.join(", ")
    }

    pub(super) fn group_key(&mut self, mut g: GroupForm, k: KeyEvent) -> Option<Overlay> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let n = self.group_candidates(&g.members, &g.remote_members).len();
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
                    let d = if k.code == KeyCode::Left { -1 } else { 1 };
                    *l = super::pressed(key.scale(), *l, k.code == KeyCode::Char(' '), d);
                }
            }
            KeyCode::Char(' ') if g.field == GroupField::Bots => {
                let picked =
                    self.group_candidates(&g.members, &g.remote_members).into_iter().nth(g.cursor).map(|c| match c {
                        GroupCandidate::Local(b) => Ok(b.id.clone()),
                        GroupCandidate::Remote { member, .. } => Err(member),
                    });
                match picked {
                    Some(Ok(id)) => {
                        g.error = None;
                        if let Some(i) = g.members.iter().position(|m| *m == id) {
                            g.members.remove(i);
                        } else {
                            g.members.push(id);
                        }
                    }
                    Some(Err(remote)) => {
                        g.error = None;
                        if let Some(i) =
                            g.remote_members.iter().position(|m| m.address.eq_ignore_ascii_case(&remote.address))
                        {
                            g.remote_members.remove(i);
                        } else {
                            g.remote_members.push(remote);
                        }
                    }
                    None => {}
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
        let remotes = if self.shared_spaces { g.remote_members.clone() } else { Vec::new() };
        if g.members.is_empty() && remotes.is_empty() {
            g.error = Some("Pick at least one bot.".into());
            return;
        }
        let typed = g.name.text.trim();
        let name = if typed.is_empty() { self.group_default_name(&g.members, &remotes) } else { typed.to_owned() };
        let mut body = json!({
            "name": name,
            "members": g.members,
            "description": g.about.text.trim(),
        });
        if self.shared_spaces {
            body["remoteMembers"] = json!(remotes);
        }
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

    #[test]
    fn an_older_host_does_not_offer_remote_bots() {
        let mut app = test_app();
        app.bots.insert("a".into(), Bot::parse(&json!({"id": "a", "name": "Ada"})).expect("a bot"));
        app.network = json!({"networks": [{"name": "home", "computers": [
            {"name": "desk", "me": true, "online": true, "agents": []},
            {"name": "laptop", "me": false, "online": true, "agents": [
                {"id": "lead", "name": "Lead", "kind": "codync"}
            ]}
        ]}]});
        assert!(
            app.group_candidates(&[], &[]).iter().all(|c| matches!(c, GroupCandidate::Local(_))),
            "no sharedSpaces in hello"
        );
        app.shared_spaces = true;
        assert!(
            app.group_candidates(&[], &[]).iter().any(|c| matches!(c, GroupCandidate::Remote { .. })),
            "this host offers peer bots"
        );
    }
}
