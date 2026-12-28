//! The focused field as it is read off an accessibility bus: a message bus of the test's own, with a made-up app on it.
#![cfg(target_os = "linux")]

use anyhow::{Result, bail, ensure};
use atspi::{Role, State, StateSet};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, fdo, interface};

/// The address of the bus, in the run of this test that has one.
const OWN_BUS: &str = "CODYNC_TEST_ACCESSIBILITY_BUS";
const PAGE: &str = "https://github.com/login";
const FRAME: &str = "https://pay.example/card";

/// A control: its role and state, its address when it is a document, and which control it is in: `None` for the app's
/// window, one that isn't there when it can't be told.
type Said = (Role, State, Option<&'static str>, Option<usize>);

#[test]
fn a_fields_page_is_read_off_the_accessibility_bus() -> Result<()> {
    match std::env::var(OWN_BUS) {
        Ok(address) => read_each(&address),
        Err(_) => on_a_bus_of_its_own("a_fields_page_is_read_off_the_accessibility_bus"),
    }
}

/// Runs `test` again with a new bus for the session's, which is found through the environment.
fn on_a_bus_of_its_own(test: &str) -> Result<()> {
    let mut daemon = Command::new("dbus-daemon");
    daemon.args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped());
    let mut daemon = match daemon.spawn() {
        Ok(daemon) => daemon,
        Err(e) if std::env::var_os("CI").is_none() => {
            eprintln!("skipped: no dbus-daemon on this computer: {e}");
            return Ok(());
        }
        Err(e) => bail!("CI needs dbus-daemon (package dbus): {e}"),
    };
    let mut address = String::new();
    let run = BufReader::new(daemon.stdout.take().expect("piped")).read_line(&mut address).and_then(|_| {
        Command::new(std::env::current_exe()?)
            .args([test, "--exact", "--nocapture"])
            .env(OWN_BUS, address.trim())
            .env("DBUS_SESSION_BUS_ADDRESS", address.trim())
            // Which window is active is then the app's word, not that of an X server this computer may run.
            .env("XDG_SESSION_TYPE", "wayland")
            .env_remove("SWAYSOCK")
            .status()
    });
    daemon.kill()?;
    daemon.wait()?;
    ensure!(run?.success(), "the field was read wrong: see above");
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn read_each(address: &str) -> Result<()> {
    let bus = Connection::session().await?;
    bus.object_server().at("/org/a11y/bus", AccessibilityBus(address.into())).await?;
    bus.request_name("org.a11y.Bus").await?;
    bus.request_name("org.a11y.atspi.Registry").await?;
    let window = |parent| (Role::Frame, State::Active, None, parent);
    let document = |role, address, parent| (role, State::Enabled, Some(address), Some(parent));
    let field = |parent| (Role::PasswordText, State::Focused, None, Some(parent));
    for (app, (shown, controls, pages)) in [
        (
            "a toolbar marked focused beside the page's field",
            vec![
                window(None),
                (Role::ToolBar, State::Focused, None, Some(0)),
                document(Role::DocumentWeb, PAGE, 0),
                field(2),
            ],
            Some(vec![PAGE]),
        ),
        (
            "a frame of another address and role",
            vec![window(None), document(Role::DocumentWeb, PAGE, 0), document(Role::Dialog, FRAME, 1), field(2)],
            Some(vec![FRAME]),
        ),
        (
            "a frame that doesn't say its address",
            vec![window(None), document(Role::DocumentWeb, PAGE, 0), document(Role::DocumentWeb, "", 1), field(2)],
            None,
        ),
        ("a window without a page", vec![window(None), field(0)], Some(vec![])),
        ("a window that doesn't say what it is in", vec![window(Some(9)), field(0)], None),
    ]
    .into_iter()
    .enumerate()
    {
        show(&bus, app, &controls).await?;
        let read = codync_computer::atspi::focused_field().await;
        let found = read.as_ref().ok().map(|field| field.pages.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(found, pages, "{shown}: {read:?}");
    }
    Ok(())
}

/// Makes `controls` the only app on the bus, its `number`th.
async fn show(bus: &Connection, number: usize, controls: &[Said]) -> Result<()> {
    const DESKTOP: &str = "/org/a11y/atspi/accessible/root";
    let place = |control: &str| format!("/org/a11y/atspi/accessible/{number}_{control}");
    let own = bus.unique_name().expect("connected to a bus").to_string();
    let at = |path: &str| anyhow::Ok((own.clone(), OwnedObjectPath::try_from(path)?));
    let server = bus.object_server();
    for (i, &(role, state, address, parent)) in controls.iter().enumerate() {
        let children = (0..controls.len()).filter(|&child| controls[child].3 == Some(i));
        let control = Control {
            role,
            state,
            also: address.map(|_| "org.a11y.atspi.Document"),
            parent: match parent {
                None => Some(at(&place("app"))?),
                Some(parent) if parent < controls.len() => Some(at(&place(&parent.to_string()))?),
                Some(_) => None,
            },
            children: children.map(|child| at(&place(&child.to_string()))).collect::<Result<_>>()?,
        };
        server.at(place(&i.to_string()), control).await?;
        if let Some(address) = address {
            server.at(place(&i.to_string()), Document(address)).await?;
        }
    }
    let around = |role, also, parent, child: &str| {
        anyhow::Ok(Control { role, state: State::Enabled, also, parent: Some(parent), children: vec![at(child)?] })
    };
    let app = around(Role::Application, Some("org.a11y.atspi.Application"), at(DESKTOP)?, &place("0"))?;
    server.at(place("app"), app).await?;
    let null = (String::new(), OwnedObjectPath::try_from("/org/a11y/atspi/null")?);
    server.remove::<Control, _>(DESKTOP).await.ok();
    server.at(DESKTOP, around(Role::DesktopFrame, None, null, &place("app"))?).await?;
    Ok(())
}

/// An object on the bus, as its connection's name and its path.
type Object = (String, OwnedObjectPath);

struct Control {
    role: Role,
    state: State,
    /// The interface it has besides the one every control has.
    also: Option<&'static str>,
    /// `None` when it can't be told.
    parent: Option<Object>,
    children: Vec<Object>,
}

#[interface(name = "org.a11y.atspi.Accessible")]
impl Control {
    fn get_role(&self) -> Role {
        self.role
    }

    fn get_state(&self) -> StateSet {
        StateSet::new(self.state)
    }

    fn get_interfaces(&self) -> Vec<&'static str> {
        std::iter::once("org.a11y.atspi.Accessible").chain(self.also).collect()
    }

    fn get_children(&self) -> Vec<Object> {
        self.children.clone()
    }

    #[zbus(property)]
    fn parent(&self) -> fdo::Result<Object> {
        self.parent.clone().ok_or_else(|| fdo::Error::Failed("it's gone".into()))
    }
}

/// A document at an address, as Chromium says it.
struct Document(&'static str);

#[interface(name = "org.a11y.atspi.Document")]
impl Document {
    fn get_attributes(&self) -> HashMap<&'static str, &'static str> {
        HashMap::from([("DocType", "html"), ("URI", self.0)])
    }
}

/// The session's service that says where the accessibility bus is: here, on the same bus.
struct AccessibilityBus(String);

#[interface(name = "org.a11y.Bus")]
impl AccessibilityBus {
    fn get_address(&self) -> &str {
        &self.0
    }
}
