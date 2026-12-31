use super::str_arg;
use crate::chat::files::{self, SharedFile};
use crate::chat::group::across;
use crate::hub::Hub;
use anyhow::{Result, anyhow, ensure};
use base64::Engine as _;
use serde_json::{Value, json};
use std::sync::Arc;

pub async fn read(hub: &Arc<Hub>, body: &Value) -> Result<Value> {
    let entry = str_arg(body, "entryId")?;
    // A message of another computer's group, by its id here: the file is there.
    if let Some((message, (row, owner))) =
        entry.split_once('@').and_then(|(id, row)| Some((id, across::reading::row(hub, row)?)))
    {
        let which = across::files::Which::Shared { message, file: str_arg(body, "fileId")? };
        let offset = body["offset"].as_u64().ok_or_else(|| anyhow!("offset must be a nonnegative integer"))?;
        let got = across::files::get(hub, &owner, &owner.group, which, offset).await;
        let (data, size) = got.map_err(|error| anyhow!("{}: {error}", row.name))?;
        return Ok(json!({"data": base64::engine::general_purpose::STANDARD.encode(data), "size": size}));
    }
    let entry = hub.store.entry(entry).ok_or_else(|| anyhow!("unknown file message"))?;
    ensure!(entry.kind == crate::store::EntryKind::Agent.as_str() && entry.data["final"] == true, "not a file message");
    let bot = entry.data["author"].as_str().ok_or_else(|| anyhow!("missing file author"))?;
    // A bot's file is in its own chat, or in a group it answered from its chat there; either way it is the bot's.
    let in_group =
        || hub.store.bot(&entry.bot_id).ok().flatten().is_some_and(|row| !row.deleted && row.config.is_group());
    ensure!(entry.bot_id == bot || in_group(), "not a bot chat file");
    let root = across::files::root_of(&hub.store, &entry).ok_or_else(|| anyhow!("unknown bot"))?;
    let id = str_arg(body, "fileId")?;
    let meta = entry.data["files"]
        .as_array()
        .and_then(|files| files.iter().find(|meta| meta["id"] == id))
        .ok_or_else(|| anyhow!("file does not belong to this message"))?;
    let meta: SharedFile = serde_json::from_value(meta.clone())?;
    let offset = body["offset"].as_u64().ok_or_else(|| anyhow!("offset must be a nonnegative integer"))?;
    let size = meta.size;
    let data = tokio::task::spawn_blocking(move || files::read(&root, &meta, offset)).await??;
    Ok(json!({"data": base64::engine::general_purpose::STANDARD.encode(data), "size": size}))
}
