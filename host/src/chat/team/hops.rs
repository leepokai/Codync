//! How many steps bots may take in a row without the user: one setting for messages between bots and for work a
//! bot's turn adds, on this computer and in the chains codync-network carries.
//!
//! A chain stopped at the limit leaves the user the Continue notice ([`super::limit`]), which starts a fresh chain.
//! The limit is the `team_max_hops` kv entry; a missing or unreadable value is [`DEFAULT_MAX_HOPS`], and a value
//! outside [`MIN_MAX_HOPS`]..=[`MAX_MAX_HOPS`] is clamped into it (a host from before the setting, or a hand-edited
//! store, must never lock bots out entirely or let a chain run away).

use crate::store::Store;
use anyhow::{Result, ensure};

/// The limit a computer uses until the user picks one.
pub const DEFAULT_MAX_HOPS: u8 = codync_network::guard::DEFAULT_MAX_HOPS;
/// The smallest the user may pick.
pub const MIN_MAX_HOPS: u8 = codync_network::guard::MIN_MAX_HOPS;
/// The largest the user may pick.
pub const MAX_MAX_HOPS: u8 = codync_network::guard::MAX_MAX_HOPS;
/// The kv key of the limit.
pub const KV: &str = "team_max_hops";

/// The handoff limit: the `team_max_hops` setting, clamped to the range, or the default when unset or unreadable.
pub fn limit(store: &Store) -> u8 {
    store.kv_get(KV).as_deref().map_or(DEFAULT_MAX_HOPS, |raw| match raw.trim().parse::<u32>() {
        Ok(value) => clamp(value),
        Err(_) => DEFAULT_MAX_HOPS,
    })
}

/// The user's choice: within the range, saved, and returned for the running host to use.
pub fn set(store: &Store, value: u32) -> Result<u8> {
    ensure!(
        (u32::from(MIN_MAX_HOPS)..=u32::from(MAX_MAX_HOPS)).contains(&value),
        "the handoff limit must be {MIN_MAX_HOPS} to {MAX_MAX_HOPS}"
    );
    store.kv_set(KV, &value.to_string())?;
    // In range, so it is a `u8`: the limit itself lives in the range, clamped on read.
    Ok(clamp(value))
}

fn clamp(value: u32) -> u8 {
    u8::try_from(value.clamp(u32::from(MIN_MAX_HOPS), u32::from(MAX_MAX_HOPS)))
        .expect("the clamped handoff limit is a u8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn store() -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-hops-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (Store::open(&dir.join("test.db")).unwrap(), dir)
    }

    #[test]
    fn unset_reads_as_fifty() {
        let (store, dir) = store();
        assert_eq!(limit(&store), DEFAULT_MAX_HOPS);
        assert_eq!(DEFAULT_MAX_HOPS, 50);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn both_ends_of_the_range_are_kept() {
        let (store, dir) = store();
        for value in [1, 100] {
            store.kv_set(KV, &value.to_string()).unwrap();
            assert_eq!(limit(&store), value);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let (store, dir) = store();
        store.kv_set(KV, "0").unwrap();
        assert_eq!(limit(&store), MIN_MAX_HOPS);
        store.kv_set(KV, "200").unwrap();
        assert_eq!(limit(&store), MAX_MAX_HOPS);
        // A value that isn't a number at all can't name a limit: the default stands.
        store.kv_set(KV, "many").unwrap();
        assert_eq!(limit(&store), DEFAULT_MAX_HOPS);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_setter_refuses_values_outside_the_range_and_saves_the_rest() {
        let (store, dir) = store();
        for bad in [0, 101] {
            assert!(set(&store, bad).is_err(), "{bad} must be refused");
            assert_eq!(limit(&store), DEFAULT_MAX_HOPS, "a refused value is not saved");
        }
        assert_eq!(set(&store, 1).unwrap(), 1);
        assert_eq!(limit(&store), 1);
        assert_eq!(set(&store, 100).unwrap(), 100);
        assert_eq!(limit(&store), 100);
        let _ = std::fs::remove_dir_all(dir);
    }
}
