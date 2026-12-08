//! The networks this computer is in, as kept between runs: kv `networks`, each with its node's
//! folder in the data directory.

use crate::store::Store;
use anyhow::{Result, bail};
use codync_network::rules::{ANY, MAX_RULES};
use codync_network::{Access, Connector, Rule};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const KV: &str = "networks";
/// The folder of the network a computer joined before it could be in several, and its connector.
const FIRST: &str = "network";
const FIRST_CONNECTOR: &str = "network_connector";
/// What a network is called when nobody named it.
pub const DEFAULT_NAME: &str = "home";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// Its node's folder, and its id in the API.
    pub id: String,
    pub name: String,
    pub connector: Connector,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// Its rules were written for the `auto` default (`Network::DEFAULT_ACCESS`). A network saved before that
    /// default keeps each computer already in it at `allow` once, with a rule ([`kept_members`]).
    #[serde(default)]
    pub auto_default: bool,
    /// Optional per-peer static/Tailscale address overrides (`peer_name_or_id -> ["host[:port]", ...]`).
    #[serde(default, alias = "peer_addrs", skip_serializing_if = "HashMap::is_empty")]
    pub peer_overrides: HashMap<String, Vec<String>>,
    /// Optional local direct IP / socket addresses to advertise in `Locate`.
    #[serde(default, alias = "advertise_addrs", skip_serializing_if = "Vec::is_empty")]
    pub advertised_addrs: Vec<String>,
}

impl Saved {
    /// A network this computer creates or joins now.
    pub fn new(id: String, name: String, connector: Connector) -> Self {
        Self {
            id,
            name,
            connector,
            rules: Vec::new(),
            auto_default: true,
            peer_overrides: HashMap::new(),
            advertised_addrs: Vec::new(),
        }
    }
}

/// `rules` with an `allow` rule at the end for each of `members` (by name) that has none of its own yet: what a
/// computer no rule matched got before the default became `auto`, so the computers already in a network keep it.
/// Without room for one each, a single `allow * → *` keeps them all (and any computer that joins later) there.
pub fn kept_members(mut rules: Vec<Rule>, members: &[String]) -> Vec<Rule> {
    let whole = |r: &Rule, member: &str| {
        r.from_agent == ANY && r.from_computer.eq_ignore_ascii_case(member) && r.to_agent == ANY
    };
    // A computer named `*` would make its rule everyone's.
    let missing: Vec<&String> =
        members.iter().filter(|m| m.as_str() != ANY && !rules.iter().any(|r| whole(r, m))).collect();
    let froms: Vec<String> = match missing.len() {
        0 => Vec::new(),
        n if rules.len() + n <= MAX_RULES => missing.iter().map(|m| format!("{ANY}@{m}")).collect(),
        _ if rules.len() < MAX_RULES => vec![ANY.to_owned()],
        _ => {
            tracing::warn!("no room for a rule that keeps the network's computers at allow");
            Vec::new()
        }
    };
    for from in froms {
        match Rule::new(Access::Allow, &from, ANY) {
            Ok(rule) => rules.push(rule),
            Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't keep a computer's access"),
        }
    }
    rules
}

/// Changes the saved network `id` and saves the list.
pub fn update(store: &Store, id: &str, change: impl FnOnce(&mut Saved)) -> Result<()> {
    let mut all = load(store);
    if let Some(saved) = all.iter_mut().find(|s| s.id == id) {
        change(saved);
    }
    save(store, &all)
}

pub fn dir(id: &str) -> PathBuf {
    crate::service::data_dir().join(id)
}

/// The networks this computer is in.
pub fn load(store: &Store) -> Vec<Saved> {
    let Some(text) = store.kv_get(KV) else { return Vec::new() };
    serde_json::from_str(&text).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the saved networks");
        Vec::new()
    })
}

pub fn save(store: &Store, all: &[Saved]) -> Result<()> {
    store.kv_set(KV, &serde_json::to_string(all)?)
}

/// Keeps the one network a computer was in before it could be in several (its folder in `data`,
/// and kv `network_connector`) as `home`. Once, before the first `load`.
pub fn migrate(store: &Store, data: &Path) -> Result<()> {
    if store.kv_get(KV).is_some() || !data.join(FIRST).join("network.json").exists() {
        return Ok(());
    }
    let connector = store.kv_get(FIRST_CONNECTOR).map_or(Ok(Connector::Public), |c| c.parse())?;
    let first = Saved {
        id: FIRST.into(),
        name: DEFAULT_NAME.into(),
        connector,
        rules: Vec::new(),
        auto_default: false,
        peer_overrides: HashMap::new(),
        advertised_addrs: Vec::new(),
    };
    save(store, &[first])?;
    store.kv_delete(FIRST_CONNECTOR)
}

/// A folder no network uses yet, and no network's name (`Network::slot` takes either):
/// `network`, then `network-<random>`.
pub fn new_id(all: &[Saved]) -> String {
    let free = |id: &str| all.iter().all(|s| s.id != id && !s.name.eq_ignore_ascii_case(id)) && !dir(id).exists();
    if free(FIRST) {
        return FIRST.into();
    }
    loop {
        let id = format!("{FIRST}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        if free(&id) {
            return id;
        }
    }
}

/// `name` as a network name (like a computer's: no spaces, `@` or `.`, which addresses use),
/// numbered when another network here has it, or has it as its id (`home-2`).
pub fn free_name(all: &[Saved], name: &str) -> Result<String> {
    let name = super::handle(name.trim());
    if name.len() > 40 {
        bail!("a network's name is at most 40 characters");
    }
    let taken = |n: &str| all.iter().any(|s| s.name.eq_ignore_ascii_case(n) || s.id == n);
    // Each network takes two: its name and its id.
    Ok(super::handles::numbered(&name, 2 * all.len(), |n| !taken(n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: &str, name: &str) -> Saved {
        Saved::new(id.into(), name.into(), Connector::Public)
    }

    #[test]
    fn the_computers_already_in_a_network_keep_allow_once() {
        let deny = Rule::new(Access::Deny, "*@server", "*").unwrap();
        let mine = Rule::new(Access::Ask, "*@Mini", "*").unwrap();
        let kept = kept_members(vec![deny.clone(), mine.clone()], &["server".into(), "mini".into(), "laptop".into()]);
        let laptop = Rule::new(Access::Allow, "*@laptop", "*").unwrap();
        // A computer with a whole-computer rule of its own keeps it; the others are added after the user's rules.
        assert_eq!(kept, [deny.clone(), mine, laptop]);
        let named_any = kept_members(vec![deny.clone()], &["*".into()]);
        assert_eq!(named_any, std::slice::from_ref(&deny), "a computer named * isn't everyone");
        // Without room for one rule each, one keeps them all.
        let kept = kept_members(vec![deny.clone(); MAX_RULES - 1], &["laptop".into(), "mini".into()]);
        assert_eq!(kept.last(), Some(&Rule::new(Access::Allow, "*", "*").unwrap()));
        assert_eq!(kept.len(), MAX_RULES);
        assert_eq!(kept_members(vec![deny; MAX_RULES], &["laptop".into()]).len(), MAX_RULES, "nothing fits");
    }

    #[test]
    fn a_taken_network_name_gets_a_number() {
        let all = [saved("network", "home"), saved("network-1", "home-2")];
        assert_eq!(free_name(&all, "Work").unwrap(), "work");
        assert_eq!(free_name(&all, "home").unwrap(), "home-3");
        assert_eq!(free_name(&all, "my.lab").unwrap(), "my-lab", "no dots: addresses use them");
        assert_eq!(free_name(&all, "network").unwrap(), "network-2", "another network's id");
    }

    #[test]
    fn the_network_a_computer_was_in_before_becomes_home() {
        let data = std::env::temp_dir().join(format!("codync-saved-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(data.join(FIRST)).unwrap();
        let store = Store::open(&data.join("test.db")).unwrap();
        migrate(&store, &data).unwrap();
        assert_eq!(load(&store), [], "no folder with a network in it yet");

        std::fs::write(data.join(FIRST).join("network.json"), "{}").unwrap();
        store.kv_set(FIRST_CONNECTOR, "private").unwrap();
        migrate(&store, &data).unwrap();
        let home = Saved {
            id: FIRST.into(),
            name: "home".into(),
            connector: Connector::Private,
            rules: Vec::new(),
            auto_default: false,
            peer_overrides: HashMap::new(),
            advertised_addrs: Vec::new(),
        };
        assert_eq!(load(&store), std::slice::from_ref(&home));
        assert_eq!(store.kv_get(FIRST_CONNECTOR), None, "kept with the network now");
        // Once: what the user changes later stays.
        save(&store, &[]).unwrap();
        migrate(&store, &data).unwrap();
        assert_eq!(load(&store), []);
        assert!(new_id(&[home]).starts_with("network-"), "the folder is taken");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn saved_deserializes_legacy_json_and_round_trips_addr_overrides() {
        let legacy = r#"[{"id":"network","name":"home","connector":"public"}]"#;
        let parsed: Vec<Saved> = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].peer_overrides, HashMap::new());
        assert_eq!(parsed[0].advertised_addrs, Vec::<String>::new());

        let mut item = Saved::new("network".into(), "home".into(), Connector::Private);
        item.peer_overrides.insert("mini".into(), vec!["100.65.200.80".into(), "mini.tail.ts.net:41641".into()]);
        item.advertised_addrs = vec!["100.64.0.10:51820".into(), "100.64.0.11".into()];
        let encoded = serde_json::to_string(&[item.clone()]).unwrap();
        assert!(encoded.contains("peer_overrides"));
        assert!(encoded.contains("advertised_addrs"));
        let decoded: Vec<Saved> = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, vec![item.clone()]);

        let aliased = r#"[{"id":"network","name":"home","connector":"private","auto_default":true,"peer_addrs":{"mini":["100.65.200.80","mini.tail.ts.net:41641"]},"advertise_addrs":["100.64.0.10:51820","100.64.0.11"]}]"#;
        let from_alias: Vec<Saved> = serde_json::from_str(aliased).unwrap();
        assert_eq!(from_alias, vec![item]);
    }
}
