//! The active window's tree as an agent reads it.

use super::bus::{TIMEOUT, active_window, connect};
use super::x11;
use anyhow::{Context, Result};
use atspi::CoordType;
use atspi::proxy::accessible::{AccessibleProxy, ObjectRefExt};
use atspi::proxy::proxy_ext::ProxyExt;
use serde_json::{Map, Value, json};

const MAX_NODES: usize = 600;
const MAX_DEPTH: usize = 30;

/// The active window's controls.
#[derive(Debug)]
pub struct UiTree {
    pub app: String,
    /// `{role, title?, description?, frame: [x, y, w, h], children?}`, frames on the whole desktop in its logical
    /// pixels.
    pub tree: Value,
}

/// The active window's controls, at most [`MAX_NODES`] of them.
pub async fn ui_tree() -> Result<UiTree> {
    let read = async {
        let a11y = connect().await?;
        let (app, window) = active_window(&a11y, &x11::keyboard().await).await?;
        let mut budget = MAX_NODES;
        let tree = Box::pin(node(a11y.connection(), &window.proxy, 0, &mut budget)).await.unwrap_or(Value::Null);
        Ok(UiTree { app, tree })
    };
    tokio::time::timeout(TIMEOUT, read).await.context("the app in front didn't answer")?
}

async fn node(conn: &zbus::Connection, el: &AccessibleProxy<'_>, depth: usize, budget: &mut usize) -> Option<Value> {
    if *budget == 0 || depth >= MAX_DEPTH {
        return None;
    }
    *budget -= 1;
    let mut n = Map::new();
    n.insert("role".into(), el.get_role_name().await.unwrap_or_default().into());
    for (key, value) in [("title", el.name().await), ("description", el.description().await)] {
        if let Some(v) = value.ok().filter(|v| !v.is_empty()) {
            n.insert(key.into(), v.chars().take(200).collect::<String>().into());
        }
    }
    if let Ok(proxies) = el.proxies().await
        && let Ok(component) = proxies.component().await
        && let Ok((x, y, w, h)) = component.get_extents(CoordType::Screen).await
    {
        n.insert("frame".into(), json!([x, y, w, h]));
    }
    let mut children = vec![];
    for child in el.get_children().await.unwrap_or_default() {
        if let Ok(c) = child.as_accessible_proxy(conn).await
            && let Some(v) = Box::pin(node(conn, &c, depth + 1, budget)).await
        {
            children.push(v);
        }
    }
    if !children.is_empty() {
        n.insert("children".into(), children.into());
    }
    Some(Value::Object(n))
}
