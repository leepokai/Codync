//! Device snapshots: a paired iPhone pushes Apple data once, and bots read it back through
//! read-only MCP tools. The host never calls the device, and never writes Apple data.

use super::devices::Caller;
use crate::hub::Hub;
use crate::store::snapshots::SnapshotError;
use crate::store::{SnapshotDomain, SnapshotMeta, snapshots};
use anyhow::Result;
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

/// A pushed payload may not exceed one mebibyte. Checked before a string is persisted and never
/// included in an analytics property or a log.
pub const MAX_SNAPSHOT_BYTES: usize = 1024 * 1024;

fn optional_str_arg<'a>(b: &'a Value, k: &str, category: &'static str) -> Result<Option<&'a str>> {
    match &b[k] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.as_str())),
        _ => Err(SnapshotError::error(category, format!("`{k}` must be a string"))),
    }
}

fn domain_arg(b: &Value) -> Result<SnapshotDomain> {
    let name = match &b["domain"] {
        Value::String(s) => s.as_str(),
        Value::Null => return Err(SnapshotError::error("invalid_domain", "`domain` is required")),
        _ => return Err(SnapshotError::error("invalid_domain", "`domain` must be a string")),
    };
    SnapshotDomain::parse(name).ok_or_else(|| SnapshotError::error("unknown_domain", "unknown snapshot domain"))
}

fn timestamp_arg(b: &Value) -> Result<i64> {
    let raw =
        b["timestamp"].as_u64().ok_or_else(|| SnapshotError::error("invalid_timestamp", "`timestamp` is required"))?;
    snapshots::timestamp_ms(raw)
}

fn push(hub: &Arc<Hub>, caller: &Caller, b: &Value) -> Result<Value> {
    let domain = domain_arg(b)?;
    let timestamp = timestamp_arg(b)?;
    let asked_device = optional_str_arg(b, "deviceId", "invalid_device")?;
    let device = snapshots::bound_device(&hub.store, caller, asked_device)?;
    let payload = match &b["payload"] {
        Value::String(s) => s.as_str(),
        Value::Null => return Err(SnapshotError::error("invalid_payload", "`payload` is required")),
        _ => return Err(SnapshotError::error("invalid_payload", "`payload` must be a string")),
    };
    let bytes = payload.len();
    if bytes > MAX_SNAPSHOT_BYTES {
        return Err(SnapshotError::error("payload_too_large", "snapshot is too large"));
    }
    serde_json::from_str::<Value>(payload)
        .map_err(|e| SnapshotError::error("invalid_payload", format!("snapshot payload isn't JSON: {e}")))?;
    hub.store.put_snapshot(&device, domain, payload, timestamp)?;
    tracing::info!(domain = domain.as_str(), bytes, "device snapshot saved");
    Ok(json!({"ok": true, "domain": domain.as_str(), "bytes": bytes, "updatedAt": timestamp}))
}

fn list(hub: &Arc<Hub>, caller: &Caller, b: &Value) -> Result<Value> {
    let asked_device = optional_str_arg(b, "deviceId", "invalid_device")?;
    let device = snapshots::bound_device(&hub.store, caller, asked_device)?;
    let all: Vec<SnapshotMeta> = hub.store.list_snapshot_meta()?;
    let mine: Vec<Value> = all
        .into_iter()
        .filter(|meta| matches!(caller, Caller::Local) || meta.device_key == device)
        .map(|meta| serde_json::to_value(meta).unwrap_or(Value::Null))
        .collect();
    Ok(json!({"snapshots": mine, "limit": MAX_SNAPSHOT_BYTES}))
}

fn clear(hub: &Arc<Hub>, caller: &Caller, b: &Value) -> Result<Value> {
    let asked_device = optional_str_arg(b, "deviceId", "invalid_device")?;
    let device = snapshots::bound_device(&hub.store, caller, asked_device)?;
    let domain = match &b["domain"] {
        Value::Null => None,
        Value::String(name) if name.is_empty() => None,
        Value::String(name) => Some(
            SnapshotDomain::parse(name)
                .ok_or_else(|| SnapshotError::error("unknown_domain", "unknown snapshot domain"))?,
        ),
        _ => return Err(SnapshotError::error("invalid_domain", "`domain` must be a string")),
    };
    let count = hub.store.clear_snapshot(&device, domain)?;
    Ok(json!({"cleared": count}))
}

pub(super) fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    let answer = match method {
        "pushDeviceSnapshot" => push(hub, caller, &b),
        "listDeviceSnapshots" => list(hub, caller, &b),
        "clearDeviceSnapshot" => clear(hub, caller, &b),
        _ => return Ok(ControlFlow::Continue(b)),
    }?;
    Ok(ControlFlow::Break(answer))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code: a panic is the failure report")]
    use super::*;
    use crate::remote::identity::Identity;
    use crate::store::tests::temp_store;
    use std::sync::Arc;

    fn hub() -> Arc<Hub> {
        let dir = std::env::temp_dir().join(format!("codync-snapshots-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let identity = Identity::load_or_create(&dir).unwrap();
        Hub::new(temp_store(), "h".into(), identity, "token".into(), 0)
    }

    fn phone(key: &str) -> Caller {
        Caller::Device { key: key.into(), scopes: vec![crate::store::Scope::Control] }
    }

    fn body(domain: &str, payload: &str) -> Value {
        json!({"domain": domain, "timestamp": 1000, "payload": payload})
    }

    #[test]
    fn a_paired_phone_pushes_and_lists_only_its_own_snapshots() {
        let hub = hub();
        snapshots::tests::authorize_device(&hub.store, "phone-a", crate::store::DeviceSource::Local, None);
        let caller = phone("phone-a");
        let saved = push(&hub, &caller, &body("health", "{\"steps\": 42}")).unwrap();
        assert_eq!(saved["domain"], "health");
        assert!(hub.store.get_snapshot(SnapshotDomain::Health).unwrap().is_some());
        let listed = list(&hub, &caller, &json!({})).unwrap();
        assert_eq!(listed["snapshots"].as_array().unwrap().len(), 1);
        assert!(listed.to_string().contains("health"));
        assert_eq!(listed["limit"], json!(MAX_SNAPSHOT_BYTES));
        assert!(!listed.to_string().contains("steps"), "the listing has no payload text");
        assert_eq!(list(&hub, &phone("phone-b"), &json!({})).unwrap()["snapshots"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn unknown_domains_and_oversized_payloads_are_refused() {
        let hub = hub();
        snapshots::tests::authorize_device(&hub.store, "phone", crate::store::DeviceSource::Local, None);
        let caller = phone("phone");
        assert!(push(&hub, &caller, &body("passwords", "{}")).is_err());
        assert!(push(&hub, &caller, &body("health", "{\"steps\": 42}")).is_ok());
        let huge = format!("{{\"data\":\"{}\"}}", "x".repeat(MAX_SNAPSHOT_BYTES));
        assert!(push(&hub, &caller, &body("health", &huge)).is_err());
        assert!(hub.store.get_snapshot(SnapshotDomain::Health).unwrap().unwrap().payload.contains("steps"));
    }

    #[test]
    fn a_phone_cannot_clear_another_devices_snapshots() {
        let hub = hub();
        hub.store.put_snapshot("phone-a", SnapshotDomain::Calendar, "{}", 1).unwrap();
        let caller = phone("phone-b");
        assert!(call(&hub, &caller, "clearDeviceSnapshot", json!({"deviceId": "phone-a"})).is_err());
        assert_eq!(
            clear(&hub, &caller, &json!({"deviceId": "phone-a"})).unwrap_err().to_string(),
            "a device can only change its own snapshots"
        );
        assert_eq!(hub.store.clear_snapshot("phone-a", None).unwrap(), 1);
    }

    #[test]
    fn clear_rejects_non_string_domain_without_deleting_snapshots() {
        let hub = hub();
        snapshots::tests::authorize_device(&hub.store, "phone-a", crate::store::DeviceSource::Local, None);
        let caller = phone("phone-a");
        push(&hub, &caller, &body("health", "{\"steps\": 1}")).unwrap();
        for bad in [json!(123), json!(true), json!(["health"]), json!({"name": "health"})] {
            let err = clear(&hub, &caller, &json!({"domain": bad})).unwrap_err();
            assert_eq!(err.downcast_ref::<SnapshotError>().unwrap().category, "invalid_domain");
        }
        assert!(hub.store.get_snapshot(SnapshotDomain::Health).unwrap().is_some());
    }

    #[test]
    fn revoking_a_device_clears_its_snapshots() {
        let hub = hub();
        snapshots::tests::authorize_device(&hub.store, "phone-a", crate::store::DeviceSource::Local, None);
        push(&hub, &phone("phone-a"), &body("contacts", "{\"count\": 3}")).unwrap();
        assert!(hub.store.get_snapshot(SnapshotDomain::Contacts).unwrap().is_some());
        assert!(hub.revoke_device("phone-a").unwrap());
        assert!(hub.store.get_snapshot(SnapshotDomain::Contacts).unwrap().is_none());
        assert_eq!(hub.store.list_snapshot_meta().unwrap(), [] as [SnapshotMeta; 0]);
    }
}
