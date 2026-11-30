//! Snapshots a paired device pushes for the host's bots to read. The payload is JSON text;
//! only its size and domain are ever logged, never its contents.

use super::Store;
use crate::LockExt;
use anyhow::{Result, anyhow};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// The Apple data domains a device may push. Unknown names are refused at the API's boundary.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotDomain {
    Calendar,
    Reminders,
    Health,
    Contacts,
}

impl SnapshotDomain {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Calendar => "calendar",
            Self::Reminders => "reminders",
            Self::Health => "health",
            Self::Contacts => "contacts",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "calendar" => Some(Self::Calendar),
            "reminders" => Some(Self::Reminders),
            "health" => Some(Self::Health),
            "contacts" => Some(Self::Contacts),
            _ => None,
        }
    }
}

/// One stored snapshot's payload and when the device captured it.
#[derive(Clone, Debug)]
pub struct DeviceSnapshot {
    pub payload: String,
    pub updated_at: i64,
}

/// What the apps may see: a snapshot exists, but not what it says.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotMeta {
    pub device_key: String,
    pub domain: SnapshotDomain,
    pub bytes: usize,
    pub updated_at: i64,
}

impl Store {
    /// Replaces this device's snapshot of `domain`. `updated_at` is the device's own clock, in
    /// milliseconds; the newest one across devices is what a bot reads.
    pub fn put_snapshot(&self, device_key: &str, domain: SnapshotDomain, payload: &str, updated_at: i64) -> Result<()> {
        self.db.locked().execute(
            "INSERT INTO device_snapshots(device_key, domain, payload, updated_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(device_key, domain) DO UPDATE SET payload = excluded.payload, updated_at = excluded.updated_at",
            params![device_key, domain.as_str(), payload, updated_at],
        )?;
        Ok(())
    }

    /// The newest snapshot of `domain`, whichever authorized device pushed it.
    pub fn get_snapshot(&self, domain: SnapshotDomain) -> Result<Option<DeviceSnapshot>> {
        Ok(self
            .db
            .locked()
            .query_row(
                "SELECT device_key, domain, payload, updated_at FROM device_snapshots
                 WHERE domain = ?1 ORDER BY updated_at DESC, device_key ASC LIMIT 1",
                [domain.as_str()],
                |r| Ok(DeviceSnapshot { payload: r.get(2)?, updated_at: r.get(3)? }),
            )
            .optional()?)
    }

    /// Metadata for every stored snapshot, with no payload text.
    pub fn list_snapshot_meta(&self) -> Result<Vec<SnapshotMeta>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT device_key, domain, length(payload), updated_at FROM device_snapshots
             ORDER BY domain, updated_at DESC",
        )?;
        Ok(st
            .query_map([], |r| {
                let bytes: i64 = r.get(2)?;
                Ok(SnapshotMeta {
                    device_key: r.get(0)?,
                    domain: SnapshotDomain::parse(&r.get::<_, String>(1)?).ok_or_else(|| {
                        rusqlite::Error::InvalidColumnType(1, "domain".into(), rusqlite::types::Type::Text)
                    })?,
                    bytes: usize::try_from(bytes).unwrap_or(usize::MAX),
                    updated_at: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Removes one domain, or every snapshot, of `device_key`; returns how many rows went.
    pub fn clear_snapshot(&self, device_key: &str, domain: Option<SnapshotDomain>) -> Result<usize> {
        let c = self.db.locked();
        Ok(match domain {
            Some(domain) => c.execute(
                "DELETE FROM device_snapshots WHERE device_key = ?1 AND domain = ?2",
                params![device_key, domain.as_str()],
            )?,
            None => c.execute("DELETE FROM device_snapshots WHERE device_key = ?1", [device_key])?,
        })
    }
}

/// The device a push or clear is bound to. A phone never names another device; the computer
/// itself may target one its host already authorized.
pub fn bound_device(store: &Store, caller: &super::super::api::devices::Caller, asked: Option<&str>) -> Result<String> {
    match caller {
        super::super::api::devices::Caller::Device { key, .. } => {
            if let Some(asked) = asked
                && asked != key
            {
                return Err(anyhow!("a device can only change its own snapshots"));
            }
            Ok(key.clone())
        }
        super::super::api::devices::Caller::Pairing { .. } => Err(anyhow!("pairing can't read snapshots")),
        super::super::api::devices::Caller::Local => match asked {
            Some(id) if store.device(id).is_some() => Ok(id.to_owned()),
            Some(_) => Err(anyhow!("that device isn't authorized on this computer")),
            None => Ok("local".to_owned()),
        },
    }
}

/// A device's clock in milliseconds, checked at the API boundary before it reaches SQLite.
pub fn timestamp_ms(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| anyhow!("timestamp is too far in the future"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn snapshots_replace_per_device_and_the_newest_one_is_read() {
        let store = crate::store::tests::temp_store();
        let payload = |text: &str| serde_json::to_string(&Value::String(text.into())).unwrap();
        store.put_snapshot("phone", SnapshotDomain::Health, &payload("steps"), 100).unwrap();
        store.put_snapshot("watch", SnapshotDomain::Health, &payload("sleep"), 200).unwrap();
        let _ = store.get_snapshot(SnapshotDomain::Health).unwrap().unwrap();
        store.put_snapshot("phone", SnapshotDomain::Health, &payload("heart"), 300).unwrap();
        let newest = store.get_snapshot(SnapshotDomain::Health).unwrap().unwrap();
        assert_eq!(newest.payload, payload("heart"));
    }

    #[test]
    fn listing_never_returns_payload_and_clear_is_scoped_to_one_device() {
        let store = crate::store::tests::temp_store();
        store.put_snapshot("phone", SnapshotDomain::Calendar, "\"private\"", 1).unwrap();
        store.put_snapshot("watch", SnapshotDomain::Contacts, "\"private\"", 2).unwrap();
        let meta = store.list_snapshot_meta().unwrap();
        assert_eq!(meta.len(), 2);
        assert!(meta.iter().all(|m| !serde_json::to_string(m).unwrap().contains("private")));
        assert_eq!(store.clear_snapshot("phone", Some(SnapshotDomain::Calendar)).unwrap(), 1);
        assert!(store.get_snapshot(SnapshotDomain::Calendar).unwrap().is_none());
        assert_eq!(store.clear_snapshot("watch", None).unwrap(), 1);
        assert_eq!(store.list_snapshot_meta().unwrap(), [] as [SnapshotMeta; 0]);
    }

    #[test]
    fn an_unknown_domain_is_not_a_domain() {
        for name in ["", "healthkit", "Health", "messages", "calendar;drop"] {
            assert!(SnapshotDomain::parse(name).is_none(), "{name}");
        }
        assert_eq!(SnapshotDomain::parse("reminders"), Some(SnapshotDomain::Reminders));
    }
}
