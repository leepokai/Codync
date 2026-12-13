//! `type_login` on Linux: the focused control of the active window, read by the host over AT-SPI
//! (the accessibility bus every Linux desktop runs), so it works without Codync Screen: on X11 and
//! Sway the driver types, elsewhere Codync Screen's portal input. The walk itself is `focus_tree.rs`.

use super::focus_tree::{self, Kind, Node};
use super::login::{Field, Refused};
use anyhow::{Context, Result, anyhow};
use atspi::connection::AccessibilityConnection;
use atspi::proxy::accessible::{AccessibleProxy, ObjectRefExt};
use atspi::proxy::proxy_ext::ProxyExt;
use atspi::{Role, State};
use std::time::Duration;

/// An app that doesn't answer when its field is read must not hang the bot's turn.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The focused control of the active window: its app, whether it's a password field, and the web
/// page it sits in. A page that doesn't say its address can't be checked, so it refuses.
pub(super) async fn focused_field() -> Result<Field, Refused> {
    focus_tree::within(TIMEOUT, read()).await
}

async fn read() -> Result<Field> {
    let a11y = AccessibilityConnection::new().await.context("AT-SPI (accessibility) isn't running")?;
    let conn = a11y.connection();
    for app in a11y.root_accessible_on_registry().await?.get_children().await? {
        let Ok(app) = app.as_accessible_proxy(conn).await else { continue };
        for win in app.get_children().await.unwrap_or_default() {
            let Ok(win) = win.into_accessible_proxy(conn).await else { continue };
            if !win.get_state().await.is_ok_and(|s| s.contains(State::Active)) {
                continue;
            }
            let app = app.name().await.unwrap_or_default();
            return focus_tree::field_in(app, Ax { conn, proxy: win }).await;
        }
    }
    Err(anyhow!("no window is active, or its app doesn't expose accessibility"))
}

/// A control on the accessibility bus.
struct Ax<'a> {
    conn: &'a zbus::Connection,
    proxy: AccessibleProxy<'a>,
}

impl Node for Ax<'_> {
    async fn focused(&self) -> bool {
        self.proxy.get_state().await.is_ok_and(|s| s.contains(State::Focused))
    }

    async fn kind(&self) -> Option<Kind> {
        Some(match self.proxy.get_role().await.ok()? {
            Role::PasswordText => Kind::Password,
            Role::DocumentWeb => Kind::WebPage,
            _ => Kind::Other,
        })
    }

    async fn children(&self) -> Vec<Self> {
        let mut found = Vec::new();
        for child in self.proxy.get_children().await.unwrap_or_default() {
            if let Ok(proxy) = child.into_accessible_proxy(self.conn).await {
                found.push(Ax { conn: self.conn, proxy });
            }
        }
        found
    }

    async fn parent(&self) -> Option<Self> {
        let proxy = self.proxy.parent().await.ok()?.into_accessible_proxy(self.conn).await.ok()?;
        Some(Ax { conn: self.conn, proxy })
    }

    async fn page_url(&self) -> Result<String> {
        Ok(self.proxy.proxies().await?.document().await?.get_attribute_value("DocURL").await?)
    }
}
