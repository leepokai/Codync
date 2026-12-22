//! Which window has the keyboard on X11, as the X server has it: the apps' own word isn't enough there, since a window
//! manager may be on the accessibility bus too and call its own window active.

use super::focus::{Front, Keyboard};
use super::process::Process;
use anyhow::{Context, Result};
use x11rb::NONE;
use x11rb::connection::Connection;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, InputFocus, Window};
use x11rb::rust_connection::RustConnection;

/// The longest title read, in the protocol's four-byte units.
const TITLE: u32 = 1024;

/// Where the keyboard's keys go; [`Keyboard::Unknown`] outside an X11 session.
pub(super) async fn keyboard() -> Keyboard {
    let Some(display) = crate::session::x11_display() else { return Keyboard::Unknown };
    let asked = tokio::task::spawn_blocking(move || ask(&display)).await;
    asked.map_err(anyhow::Error::from).flatten().unwrap_or_else(|e| {
        tracing::warn!(error = format!("{e:#}"), "the X server doesn't say which window has the keyboard");
        Keyboard::Unknown
    })
}

fn ask(display: &str) -> Result<Keyboard> {
    let (x, screen) = x11rb::connect(Some(display))?;
    let Some(window) = focus(&x, x.setup().roots[screen].root)? else { return Ok(Keyboard::Nowhere) };
    Ok(Keyboard::To(Front { window, process: Process::of(pid(&x, window)?), title: title(&x, window)? }))
}

/// The window with the input focus. When that's the whole screen, as without a window manager, keys go to the window
/// under the pointer.
fn focus(x: &RustConnection, root: Window) -> Result<Option<Window>> {
    let focus = x.get_input_focus()?.reply()?.focus;
    if focus != root && focus != u32::from(InputFocus::POINTER_ROOT) {
        return Ok((focus != NONE).then_some(focus));
    }
    let mut window = root;
    loop {
        match x.query_pointer(window)?.reply()?.child {
            NONE => return Ok((window != root).then_some(window)),
            child => window = child,
        }
    }
}

/// The process that made `window`, by its connection to the X server. A window's own `_NET_WM_PID` is only what its app
/// wrote there.
fn pid(x: &RustConnection, window: Window) -> Result<u32> {
    let spec = ClientIdSpec { client: window, mask: ClientIdMask::LOCAL_CLIENT_PID };
    let ids = x.res_query_client_ids(&[spec])?.reply()?.ids;
    ids.iter().find_map(|id| id.value.first().copied()).context("it doesn't know the window's process")
}

/// The title of `window`, or of the nearest one around it that has any: some toolkits give the keyboard to an untitled
/// window inside the titled one.
fn title(x: &RustConnection, mut window: Window) -> Result<String> {
    let atom = |name: &[u8]| anyhow::Ok(x.intern_atom(false, name)?.reply()?.atom);
    let (name, utf8) = (atom(b"_NET_WM_NAME")?, atom(b"UTF8_STRING")?);
    while window != NONE {
        let title = x.get_property(false, window, name, utf8, 0, TITLE)?.reply()?.value;
        if !title.is_empty() {
            return Ok(String::from_utf8_lossy(&title).into_owned());
        }
        window = x.query_tree(window)?.reply()?.parent;
    }
    Ok(String::new())
}
