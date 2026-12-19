//! The tree as AT-SPI serves it.

use super::tree::{self, Kind, Node};
use crate::FocusedField;
use anyhow::{Context, Result, anyhow};
use atspi::connection::AccessibilityConnection;
use atspi::proxy::accessible::{AccessibleProxy, ObjectRefExt};
use atspi::proxy::proxy_ext::ProxyExt;
use atspi::{Role, State};
use std::time::Duration;

/// An app that doesn't answer when its field is read must not hang its caller.
pub(super) const TIMEOUT: Duration = Duration::from_secs(10);

/// The focused control of the active window: its app, whether it's a password field, and the web
/// page it sits in. A page that doesn't say its address can't be checked, so it fails.
pub async fn focused_field() -> Result<FocusedField> {
    tree::within(TIMEOUT, read()).await
}

/// Whether this desktop has an accessibility service: running, or started when an app asks. Starts nothing.
pub async fn available() -> bool {
    const SERVICE: &str = "org.a11y.Bus";
    let look = async {
        let session = zbus::Connection::session().await?;
        let bus = zbus::fdo::DBusProxy::new(&session).await?;
        let known = bus.list_names().await?.into_iter().chain(bus.list_activatable_names().await?);
        anyhow::Ok(known.into_iter().any(|name| name.as_str() == SERVICE))
    };
    matches!(tokio::time::timeout(TIMEOUT, look).await, Ok(Ok(true)))
}

async fn read() -> Result<FocusedField> {
    let a11y = connect().await?;
    let conn = a11y.connection();
    let (app, proxy) = active_window(&a11y).await?;
    tree::field_in(app, Ax { conn, proxy }).await
}

pub(super) async fn connect() -> Result<AccessibilityConnection> {
    AccessibilityConnection::new().await.context("AT-SPI (accessibility) isn't running")
}

/// The active window and its app's name.
pub(super) async fn active_window(a11y: &AccessibilityConnection) -> Result<(String, AccessibleProxy<'_>)> {
    let conn = a11y.connection();
    for app in a11y.root_accessible_on_registry().await?.get_children().await? {
        let Ok(app) = app.as_accessible_proxy(conn).await else { continue };
        for win in app.get_children().await.unwrap_or_default() {
            let Ok(win) = win.into_accessible_proxy(conn).await else { continue };
            if win.get_state().await.is_ok_and(|s| s.contains(State::Active)) {
                return Ok((app.name().await.unwrap_or_default(), win));
            }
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
