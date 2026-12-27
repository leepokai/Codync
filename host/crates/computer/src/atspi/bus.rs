//! The apps, their windows and controls as AT-SPI serves them.

use super::focus::{self, App, Keyboard, Window};
use super::page;
use super::process::Process;
use super::tree::{self, Kind, Node};
use super::x11;
use crate::FocusedField;
use anyhow::{Context, Result};
use atspi::connection::AccessibilityConnection;
use atspi::proxy::accessible::{AccessibleProxy, ObjectRefExt};
use atspi::proxy::proxy_ext::ProxyExt;
use atspi::{AtspiError, ObjectRefOwned, Role, State};
use std::collections::HashMap;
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
    let keyboard = x11::keyboard().await;
    let (app, window) = active_window(&a11y, &keyboard).await?;
    let field = tree::field_in(app, window).await?;
    keyboard.unmoved(&x11::keyboard().await)?;
    Ok(field)
}

pub(super) async fn connect() -> Result<AccessibilityConnection> {
    AccessibilityConnection::new().await.context("AT-SPI (accessibility) isn't running")
}

/// The window with the keyboard and its app's name.
pub(super) async fn active_window<'a>(
    a11y: &'a AccessibilityConnection,
    keyboard: &Keyboard,
) -> Result<(String, Ax<'a>)> {
    let conn = a11y.connection();
    let mut apps = Vec::new();
    for app in a11y.root_accessible_on_registry().await?.get_children().await? {
        if let Ok(proxy) = app.into_accessible_proxy(conn).await {
            apps.push(Ax { conn, proxy });
        }
    }
    focus::window(apps, keyboard).await
}

/// An app, a window or a control on the accessibility bus.
pub(super) struct Ax<'a> {
    conn: &'a zbus::Connection,
    pub proxy: AccessibleProxy<'a>,
}

impl Ax<'_> {
    async fn is(&self, state: State) -> bool {
        self.proxy.get_state().await.is_ok_and(|states| states.contains(state))
    }
}

impl App for Ax<'_> {
    type Node = Self;

    async fn process(&self) -> Option<Process> {
        let bus = zbus::fdo::DBusProxy::new(self.conn).await.ok()?;
        let pid = bus.get_connection_unix_process_id(self.proxy.inner().destination().clone()).await.ok()?;
        tokio::task::spawn_blocking(move || Process::of(pid)).await.ok()?
    }

    async fn name(&self) -> String {
        self.proxy.name().await.unwrap_or_default()
    }

    async fn windows(&self) -> Vec<Window<Self>> {
        let mut found = Vec::new();
        for node in self.children().await {
            found.push(Window { title: node.name().await, active: node.is(State::Active).await, node });
        }
        found
    }
}

impl Node for Ax<'_> {
    async fn focused(&self) -> bool {
        self.is(State::Focused).await
    }

    async fn kind(&self) -> Option<Kind> {
        Some(match self.proxy.get_role().await.ok()? {
            Role::PasswordText => Kind::Password,
            Role::Entry | Role::Text | Role::Terminal => Kind::Text,
            _ if self.is(State::Editable).await => Kind::Text,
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

    async fn parent(&self) -> Result<Option<Self>> {
        let parent = self.proxy.parent().await?;
        // The top's null reference is one by its path: read as a property, `is_null` doesn't know it.
        if parent.path() == ObjectRefOwned::default().path() {
            return Ok(None);
        }
        Ok(Some(Ax { conn: self.conn, proxy: parent.into_accessible_proxy(self.conn).await? }))
    }

    async fn page(&self) -> Result<Option<String>> {
        let attributes = match self.proxy.proxies().await?.document().await {
            Ok(document) => document.get_attributes().await?,
            Err(AtspiError::InterfaceNotAvailable(_)) => HashMap::new(),
            Err(error) => return Err(error.into()),
        };
        let page_role = self.proxy.get_role().await? == Role::DocumentWeb;
        Ok(page::address(&attributes, page_role)?.map(str::to_owned))
    }
}
