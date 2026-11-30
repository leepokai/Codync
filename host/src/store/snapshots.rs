//! Snapshots a paired device pushes for the host's bots to read. The payload is JSON text;
//! only its size and domain are ever logged, never its contents.

use super::{Store, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// A snapshot operation that was refused, with a privacy-safe category for analytics
/// (never the payload, device identity or timestamp).
#[derive(Debug)]
pub struct SnapshotError {
    pub category: &'static str,
    message: String,
}

impl SnapshotError {
    pub fn error(category: &'static str, message: impl Into<String>) -> anyhow::Error {
        Self { category, message: message.into() }.into()
    }
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SnapshotError {}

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

    /// The newest snapshot of `domain` from a still-authorized device (or `"local"`).
    pub fn get_snapshot(&self, domain: SnapshotDomain) -> Result<Option<DeviceSnapshot>> {
        Ok(self
            .db
            .locked()
            .query_row(
                "SELECT s.device_key, s.domain, s.payload, s.updated_at
                 FROM device_snapshots s
                 WHERE s.domain = ?1
                   AND (
                     s.device_key = 'local'
                     OR EXISTS (
                       SELECT 1 FROM devices d
                       WHERE d.key = s.device_key
                         AND (d.source != 'account' OR (d.lease_until IS NOT NULL AND d.lease_until > ?2))
                     )
                   )
                 ORDER BY s.updated_at DESC, s.device_key ASC LIMIT 1",
                params![domain.as_str(), now_ms()],
                |r| Ok(DeviceSnapshot { payload: r.get(2)?, updated_at: r.get(3)? }),
            )
            .optional()?)
    }

    /// Metadata for every stored snapshot, with no payload text.
    pub fn list_snapshot_meta(&self) -> Result<Vec<SnapshotMeta>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT device_key, domain, length(CAST(payload AS BLOB)), updated_at FROM device_snapshots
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

/// Removes every snapshot of `device_key` inside the caller's device-removal transaction.
pub(super) fn clear_device_snapshots(tx: &rusqlite::Transaction, device_key: &str) -> rusqlite::Result<usize> {
    tx.execute("DELETE FROM device_snapshots WHERE device_key = ?1", [device_key])
}

/// The device a push or clear is bound to. A phone never names another device; the computer
/// itself may target one its host already authorized.
pub fn bound_device(store: &Store, caller: &super::super::api::devices::Caller, asked: Option<&str>) -> Result<String> {
    match caller {
        super::super::api::devices::Caller::Device { key, .. } => {
            if let Some(asked) = asked
                && asked != key
            {
                return Err(SnapshotError::error("unauthorized_device", "a device can only change its own snapshots"));
            }
            Ok(key.clone())
        }
        super::super::api::devices::Caller::Pairing { .. } => {
            Err(SnapshotError::error("unauthorized_device", "pairing can't read snapshots"))
        }
        super::super::api::devices::Caller::Local => match asked {
            Some(id) if store.device(id).is_some() => Ok(id.to_owned()),
            Some(_) => {
                Err(SnapshotError::error("unauthorized_device", "that device isn't authorized on this computer"))
            }
            None => Ok("local".to_owned()),
        },
    }
}

/// A device's clock in milliseconds, checked at the API boundary before it reaches SQLite.
pub fn timestamp_ms(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| SnapshotError::error("invalid_timestamp", "timestamp is too far in the future"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::{Device, DeviceAccount, DeviceSource, Scope};
    use serde_json::Value;

    pub(crate) fn authorize_device(store: &Store, key: &str, source: DeviceSource, lease_until: Option<i64>) {
        store
            .put_device(&Device {
                key: key.into(),
                name: key.into(),
                platform: "ios".into(),
                source,
                grant_id: None,
                scopes: vec![Scope::Control],
                lease_until,
                created_at: 1,
                last_seen_at: None,
                account: DeviceAccount::Unrecorded,
            })
            .unwrap();
    }

    #[test]
    fn snapshots_replace_per_device_and_the_newest_one_is_read() {
        let store = crate::store::tests::temp_store();
        authorize_device(&store, "phone", DeviceSource::Local, None);
        authorize_device(&store, "watch", DeviceSource::Local, None);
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
        authorize_device(&store, "phone", DeviceSource::Local, None);
        authorize_device(&store, "watch", DeviceSource::Local, None);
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
    fn unauthorized_or_expired_devices_are_ignored_when_reading_snapshots() {
        let store = crate::store::tests::temp_store();
        authorize_device(&store, "phone", DeviceSource::Local, None);
        authorize_device(&store, "expired", DeviceSource::Account, Some(now_ms() - 1_000));
        authorize_device(&store, "active-account", DeviceSource::Account, Some(now_ms() + 60_000));

        store.put_snapshot("phone", SnapshotDomain::Contacts, "\"authorized\"", 100).unwrap();
        store.put_snapshot("rogue", SnapshotDomain::Contacts, "\"rogue\"", 900).unwrap();
        store.put_snapshot("expired", SnapshotDomain::Contacts, "\"expired\"", 800).unwrap();
        let got = store.get_snapshot(SnapshotDomain::Contacts).unwrap().unwrap();
        assert_eq!(got.payload, "\"authorized\"");

        store.put_snapshot("active-account", SnapshotDomain::Contacts, "\"account-ok\"", 500).unwrap();
        assert_eq!(store.get_snapshot(SnapshotDomain::Contacts).unwrap().unwrap().payload, "\"account-ok\"");

        assert!(store.remove_device("active-account").unwrap());
        assert_eq!(store.get_snapshot(SnapshotDomain::Contacts).unwrap().unwrap().payload, "\"authorized\"");
        assert!(store.list_snapshot_meta().unwrap().iter().all(|m| m.device_key != "active-account"));
    }

    #[test]
    fn list_snapshot_meta_counts_utf8_bytes_not_characters() {
        let store = crate::store::tests::temp_store();
        let payload = r#"{"note":"你好 👋"}"#;
        assert_ne!(payload.len(), payload.chars().count());
        store.put_snapshot("local", SnapshotDomain::Reminders, payload, 10).unwrap();
        let meta = store.list_snapshot_meta().unwrap();
        assert_eq!(meta.len(), 1);
        assert_eq!(meta[0].bytes, payload.len());
    }

    #[test]
    fn an_unknown_domain_is_not_a_domain() {
        for name in ["", "healthkit", "Health", "messages", "calendar;drop"] {
            assert!(SnapshotDomain::parse(name).is_none(), "{name}");
        }
        assert_eq!(SnapshotDomain::parse("reminders"), Some(SnapshotDomain::Reminders));
    }
}
