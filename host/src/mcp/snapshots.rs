//! The built-in read-only MCP server for snapshots a paired device pushed. There is no write
//! tool here: the only way to change a snapshot is a device calling `pushDeviceSnapshot`.

use crate::hub::Hub;
use crate::store::SnapshotDomain;
use anyhow::{Result, bail};
use codync_agent::acp;
use serde_json::{Value, json};

/// The text sent with the tool list: a refusal to write, and no mention of stored contents.
pub const INSTRUCTIONS: &str = "These tools read snapshots a paired device pushed to this computer. \
They are read-only: never try to create, edit or delete Apple calendar, reminder, contact or health data from them.";

/// The bytes of a snapshot passed to an agent's session. A 1 MiB stored payload must not flood a
/// turn, so it is capped to the size of a team message; the response says it was truncated.
const READ_BYTES: usize = 32_000;

/// One tool per domain, with the same shape: no arguments, and a read-only hint.
pub fn tools() -> Value {
    let tool = |name: &str, description: &str| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true},
        })
    };
    json!([
        tool(
            "get_health_snapshot",
            "Read the newest health summary a paired device pushed. It can be stale: check updatedAt. Never writes health data."
        ),
        tool(
            "get_calendar_snapshot",
            "Read the newest calendar snapshot a paired device pushed. It can be stale: check updatedAt. Never writes events."
        ),
        tool(
            "get_reminders_snapshot",
            "Read the newest reminders snapshot a paired device pushed. It can be stale: check updatedAt. Never writes reminders."
        ),
        tool(
            "get_contacts_snapshot",
            "Read the newest contacts snapshot a paired device pushed. It can be stale: check updatedAt. Never writes contacts."
        ),
    ])
}

/// A tool name is fixed here and nowhere else, so an unknown name can't reach the store.
fn domain_of(name: &str) -> Option<SnapshotDomain> {
    match name {
        "get_health_snapshot" => Some(SnapshotDomain::Health),
        "get_calendar_snapshot" => Some(SnapshotDomain::Calendar),
        "get_reminders_snapshot" => Some(SnapshotDomain::Reminders),
        "get_contacts_snapshot" => Some(SnapshotDomain::Contacts),
        _ => None,
    }
}

/// Parses the stored JSON and returns it as text content, with its age and source. Never logs
/// the payload: only the tool name, its size and a successful read are traced.
pub fn read(store: &crate::store::Store, name: &str) -> Result<Value> {
    let domain = domain_of(name).ok_or_else(|| anyhow::anyhow!("unknown snapshot tool"))?;
    let Some(snapshot) = store.get_snapshot(domain)? else {
        return Ok(json!({"content": [{"type": "text", "text": "No snapshot has been pushed yet."}], "isError": true}));
    };
    let parsed: Value = serde_json::from_str(&snapshot.payload)?;
    let full = parsed.to_string();
    let shown = acp::truncate(&full, READ_BYTES);
    let notice =
        if shown.len() < full.len() { "\n[Snapshot shortened before being sent to this session.]" } else { "" };
    let text = format!(
        "Source: a paired device · Updated at: {} ms since the Unix epoch · Domain: {}\n{}{}",
        snapshot.updated_at,
        domain.as_str(),
        shown,
        notice
    );
    tracing::info!(tool = name, bytes = full.len(), "snapshot read");
    Ok(json!({"content": [{"type": "text", "text": text}]}))
}

/// A tool call through the host's read-only method; `botId` identifies the calling session.
pub async fn tool_call(hub: &std::sync::Arc<Hub>, bot_id: &str, name: &str, args: &Value) -> Result<Value> {
    let (hub, bot, name, args) = (hub.clone(), bot_id.to_owned(), name.to_owned(), args.clone());
    let answer = tokio::task::spawn_blocking(move || -> Result<Value> {
        if !args.as_object().is_none_or(serde_json::Map::is_empty) {
            bail!("snapshot tools take no arguments");
        }
        if hub.store.bot(&bot)?.is_none() {
            bail!("unknown bot");
        }
        read(&hub.store, &name)
    })
    .await??;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;

    #[test]
    fn only_four_read_only_tools_are_offered() {
        let list = tools();
        let array = list.as_array().unwrap();
        assert_eq!(array.len(), 4);
        for tool in array {
            assert_eq!(tool["annotations"]["readOnlyHint"], true);
            assert!(tool["description"].as_str().unwrap().to_lowercase().contains("never writes"));
            assert!(tool["inputSchema"]["properties"].as_object().unwrap().is_empty());
        }
        for name in ["write_health_snapshot", "clear_health_snapshot", "pushDeviceSnapshot"] {
            assert!(domain_of(name).is_none(), "{name} must not exist");
        }
    }

    #[test]
    fn a_read_returns_the_stored_json_and_never_the_device_key() {
        let store = temp_store();
        crate::store::snapshots::tests::authorize_device(
            &store,
            "phone-secret",
            crate::store::DeviceSource::Local,
            None,
        );
        store.put_snapshot("phone-secret", SnapshotDomain::Health, "{\"steps\":42}", 7).unwrap();
        let answer = read(&store, "get_health_snapshot").unwrap();
        let text = answer["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"steps\":42") && text.contains("Updated at: 7"));
        assert!(!text.contains("phone-secret"), "the source is not a device identifier");
        assert_eq!(read(&store, "get_calendar_snapshot").unwrap()["isError"], true);
    }

    #[test]
    fn an_oversized_stored_payload_is_shortened_before_it_reaches_the_agent() {
        let store = temp_store();
        crate::store::snapshots::tests::authorize_device(&store, "phone", crate::store::DeviceSource::Local, None);
        let payload = format!("{{\"notes\":\"{}\"}}", "x".repeat(40_000));
        store.put_snapshot("phone", SnapshotDomain::Contacts, &payload, 1).unwrap();
        let text = read(&store, "get_contacts_snapshot").unwrap()["content"][0]["text"].as_str().unwrap().to_owned();
        assert!(text.contains("Snapshot shortened"));
        assert!(text.len() < READ_BYTES + 500);
    }
}
