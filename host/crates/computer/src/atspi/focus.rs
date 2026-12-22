//! What typing goes into: the window with the keyboard, then the text field inside it. The X server (`x11.rs`) and the
//! accessibility bus (`bus.rs`) are asked elsewhere; what their answers amount to is decided here, so what is refused is
//! tested without either.

use super::process::Process;
use super::tree::{Kind, Node};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{StreamExt, stream};
use std::fmt;

/// The most controls of a window looked at for the focused ones. A long page has ten thousand.
const MAX_NODES: usize = 20_000;

/// How many of them are looked at together: one by one, a long page takes most of a minute.
const AT_ONCE: usize = 32;

/// The error of a window in front that shows none of its controls: its app isn't on the accessibility bus, or is a
/// browser that keeps its page off it.
#[derive(Debug)]
pub struct NotShown;

impl fmt::Display for NotShown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "the window in front doesn't show its controls to accessibility; a Chromium browser does when started with \
             --force-renderer-accessibility and ACCESSIBILITY_ENABLED=1, Firefox with GNOME_ACCESSIBILITY=1",
        )
    }
}

impl std::error::Error for NotShown {}

/// Where the keyboard's keys go.
pub(super) enum Keyboard {
    /// Only the apps know: a Wayland session, or an X server that doesn't say whose window it is.
    Unknown,
    /// To no window.
    Nowhere,
    To(Front),
}

/// The window with the keyboard, as the X server has it.
pub(super) struct Front {
    pub window: u32,
    /// The one that made it, if the X server knows: not when it runs on another computer.
    pub process: Option<Process>,
    pub title: String,
}

/// An app on the accessibility bus.
pub(super) trait App {
    type Node;
    /// The one connected to the bus, as the bus has it.
    async fn process(&self) -> Option<Process>;
    async fn name(&self) -> String;
    async fn windows(&self) -> Vec<Window<Self::Node>>;
}

/// A window as its app describes it.
pub(super) struct Window<N> {
    pub title: String,
    /// Its app calls it active.
    pub active: bool,
    pub node: N,
}

impl Keyboard {
    /// Refuses once another window has the keyboard in `later`: a large page takes seconds to read.
    pub(super) fn unmoved(&self, later: &Self) -> Result<()> {
        ensure!(self.window() == later.window(), "another window took the keyboard while the field was being read");
        Ok(())
    }

    fn window(&self) -> Option<u32> {
        match self {
            Self::To(front) => Some(front.window),
            Self::Unknown | Self::Nowhere => None,
        }
    }
}

/// The window with the keyboard and its app's name. When the X server says which one that is, only the app that made it
/// counts: another may call its own window active too, as a window manager does. Otherwise it's the first window an app
/// calls active.
pub(super) async fn window<A: App>(apps: Vec<A>, keyboard: &Keyboard) -> Result<(String, A::Node)> {
    let front = match keyboard {
        Keyboard::To(front) => front,
        Keyboard::Nowhere => bail!("no window has the keyboard"),
        Keyboard::Unknown => return called_active(apps).await,
    };
    let mut own = Vec::new();
    for app in apps {
        if let (Some(front), Some(process)) = (&front.process, app.process().await)
            && process.same_app(front)
        {
            let name = app.name().await;
            own.extend(app.windows().await.into_iter().map(|window| (name.clone(), window)));
        }
    }
    ensure!(!own.is_empty(), NotShown);
    // The app tells its own windows apart: the one it calls active. Chromium learns that only as a window is activated, so
    // it may call none active; then it must have one titled window, and that title be the one in front.
    let told = own.iter().any(|(_, window)| window.active);
    own.retain(|(_, window)| if told { window.active } else { !window.title.is_empty() });
    match <[_; 1]>::try_from(own) {
        Ok([(app, window)]) if told || front.titles(&window.title) => Ok((app, window.node)),
        _ => bail!("can't tell which window of the app in front ({:?}) has the keyboard", front.title),
    }
}

impl Front {
    /// Whether `name`, what an app calls one of its windows, can be this one's: the title, or more than it (a browser
    /// adds that the window is a private one, or whose profile it is).
    fn titles(&self, name: &str) -> bool {
        !self.title.is_empty() && name.starts_with(&self.title)
    }
}

async fn called_active<A: App>(apps: Vec<A>) -> Result<(String, A::Node)> {
    for app in apps {
        if let Some(window) = app.windows().await.into_iter().find(|window| window.active) {
            return Ok((app.name().await, window.node));
        }
    }
    bail!("no window is active, or its app doesn't expose accessibility")
}

/// The text field of `window` that typing goes into, and which kind it is: the only one marked focused. A browser marks
/// one control in each page and toolbar it draws, and leaves a page's mark while its address bar or a dialog has the
/// keyboard, so the whole window is looked at and two marked fields refuse.
pub(super) async fn field<N: Node>(window: N) -> Result<(Kind, N)> {
    let mut focused = None;
    let mut seen = 0;
    let mut level = vec![window];
    while !level.is_empty() {
        seen += level.len();
        ensure!(seen <= MAX_NODES, "the window has too many controls to find the focused one");
        let mut looks = stream::iter(level.into_iter().map(look)).buffer_unordered(AT_ONCE);
        let mut below = Vec::new();
        while let Some(look) = looks.next().await {
            match look? {
                Look::Field(kind, control) => {
                    ensure!(
                        focused.is_none(),
                        "more than one text field is marked focused; click the sign-in field again"
                    );
                    focused = Some((kind, control));
                }
                Look::Other(children) => below.extend(children),
            }
        }
        level = below;
    }
    ensure!(focused.is_some() || seen > 1, NotShown);
    focused
        .context("no text field has focus; click the sign-in field, and close a menu or list open over it with Escape")
}

/// What a control is to the search for the focused field.
enum Look<N> {
    /// A text field marked focused. What it's made of isn't looked at: an editable combo box has a field of its own.
    Field(Kind, N),
    /// Any other, and what it holds.
    Other(Vec<N>),
}

async fn look<N: Node>(control: N) -> Result<Look<N>> {
    if control.focused().await {
        let kind = control.kind().await.context("the focused control doesn't say what it is")?;
        if matches!(kind, Kind::Password | Kind::Text) {
            return Ok(Look::Field(kind, control));
        }
    }
    Ok(Look::Other(control.children().await))
}

#[cfg(test)]
mod tests {
    use super::super::tree::tests::{Fake, fake};
    use super::super::tree::{field_in, within};
    use super::*;
    use std::time::Duration;

    const TITLE: &str = "Sign in to GitHub - Chromium";

    /// An app: its process, its name, and its windows as title and whether it calls them active.
    struct FakeApp(u32, &'static str, Vec<(&'static str, bool)>);

    #[expect(clippy::unused_async_trait_impl, reason = "the fake app answers at once; `App` is async for AT-SPI")]
    impl App for FakeApp {
        /// Its place among the app's windows.
        type Node = usize;
        async fn process(&self) -> Option<Process> {
            Some(Process { pid: self.0, flatpak: None })
        }
        async fn name(&self) -> String {
            self.1.into()
        }
        async fn windows(&self) -> Vec<Window<usize>> {
            let window = |(node, (title, active)): (usize, &(&str, bool))| Window {
                title: (*title).into(),
                active: *active,
                node,
            };
            self.2.iter().enumerate().map(window).collect()
        }
    }

    /// The X server's word: the keyboard is in a window of process `pid`.
    fn keyboard(window: u32, pid: u32, title: &str) -> Keyboard {
        Keyboard::To(Front { window, process: Some(Process { pid, flatpak: None }), title: title.into() })
    }

    /// A desktop where xfwm4 (process 10) is first on the bus and calls a window of its own active, beside `windows` of
    /// Chromium (process 20).
    async fn chosen(windows: &[(&'static str, bool)], keyboard: &Keyboard) -> Result<(String, usize)> {
        let apps = vec![FakeApp(10, "xfwm4", vec![("", true)]), FakeApp(20, "Chromium", windows.to_vec())];
        window(apps, keyboard).await
    }

    #[tokio::test]
    async fn on_x11_the_window_with_the_keyboard_counts_not_the_first_that_calls_itself_active() {
        for says_active in [true, false] {
            let windows = [(TITLE, says_active)];
            let (app, _) = chosen(&windows, &keyboard(1, 20, TITLE)).await.unwrap();
            assert_eq!(app, "Chromium");
            let (app, _) = chosen(&windows, &Keyboard::Unknown).await.unwrap();
            assert_eq!(app, "xfwm4", "only the apps' word");
        }
    }

    #[tokio::test]
    async fn a_window_whose_app_isnt_on_the_bus_refuses() {
        let elsewhere = Keyboard::To(Front { window: 1, process: None, title: TITLE.into() });
        for front in [keyboard(1, 30, TITLE), elsewhere] {
            assert!(chosen(&[(TITLE, true)], &front).await.unwrap_err().is::<NotShown>());
        }
        assert!(chosen(&[(TITLE, true)], &Keyboard::Nowhere).await.is_err());
    }

    #[tokio::test]
    async fn the_active_one_of_an_apps_windows_is_the_one_in_front() {
        // The private window's X title doesn't say it's one, so it reads like the other window's name.
        let windows = [(TITLE, false), ("Sign in to GitHub - Chromium (Incognito)", true)];
        assert_eq!(chosen(&windows, &keyboard(1, 20, TITLE)).await.unwrap().1, 1);
        assert!(chosen(&[(TITLE, true), ("Mail - Chromium", true)], &keyboard(1, 20, TITLE)).await.is_err());
    }

    #[tokio::test]
    async fn without_an_active_window_only_a_sole_titled_one_with_the_title_in_front_counts() {
        let private = "Sign in to GitHub - Chromium (Incognito)";
        for (windows, title, found) in [
            (vec![("", false), (TITLE, false)], TITLE, Some(1)),
            (vec![(private, false)], TITLE, Some(0)),
            (vec![("Mail - Chromium", false)], TITLE, None),
            (vec![(TITLE, false), (private, false)], TITLE, None),
            (vec![(TITLE, false)], "", None),
            (vec![("", false)], "", None),
        ] {
            let window = chosen(&windows, &keyboard(1, 20, title)).await.ok().map(|(_, window)| window);
            assert_eq!(window, found, "{windows:?} with {title:?} in front");
        }
    }

    #[test]
    fn the_keyboard_moving_to_another_window_meanwhile_refuses() {
        let read = keyboard(1, 20, TITLE);
        assert!(read.unmoved(&keyboard(1, 20, "Signing in - Chromium")).is_ok(), "the same window, retitled");
        for later in [keyboard(2, 20, TITLE), Keyboard::Nowhere, Keyboard::Unknown] {
            assert!(read.unmoved(&later).is_err());
        }
        assert!(Keyboard::Unknown.unmoved(&Keyboard::Unknown).is_ok(), "nothing to compare on Wayland");
    }

    /// The text field with the keyboard in a window of `controls`, as kind, focus and parent.
    async fn focused(controls: &[(Kind, bool, usize)]) -> Result<Kind> {
        let window = (Kind::Other, false, None, None);
        let controls = controls.iter().map(|&(kind, focused, parent)| (kind, focused, None, Some(parent)));
        let (kind, _): (_, Fake) = field(fake(std::iter::once(window).chain(controls).collect())).await?;
        Ok(kind)
    }

    #[tokio::test]
    async fn only_one_text_field_may_be_marked_focused() {
        // A browser's address bar with the keyboard, and the page's field it left marked.
        let error = focused(&[(Kind::Text, true, 0), (Kind::Other, false, 0), (Kind::Password, true, 2)]).await;
        assert!(format!("{:#}", error.unwrap_err()).contains("more than one text field"));
        let combo = focused(&[(Kind::Text, true, 0), (Kind::Text, true, 1)]).await;
        assert_eq!(combo.unwrap(), Kind::Text, "a field and the one it's made of");
        let error = focused(&[(Kind::Other, true, 0), (Kind::Other, true, 1)]).await;
        assert!(format!("{:#}", error.unwrap_err()).contains("no text field has focus"));
    }

    #[tokio::test]
    async fn a_window_that_cant_be_searched_refuses() {
        let bare = fake(vec![(Kind::Other, false, None, None)]);
        let error = within(Duration::from_secs(5), field_in("Chromium".into(), bare)).await.unwrap_err();
        assert!(error.is::<NotShown>(), "one that shows nothing, told apart by the caller too: {error:#}");
        let endless = field(fake(vec![(Kind::Other, false, None, Some(0)); 2])).await.err().unwrap();
        assert!(format!("{endless:#}").contains("too many controls"), "one that holds itself");
        let silent = field(fake(vec![(Kind::Other, true, None, None)]).silent(0)).await.err().unwrap();
        assert!(format!("{silent:#}").contains("doesn't say what it is"), "a focused control of any kind");
    }
}
