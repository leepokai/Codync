//! How the focused field is read from the active window's accessibility tree, apart from AT-SPI itself (`bus.rs`
//! implements [`Node`] over it), so what it refuses is tested against a fake tree.

use super::focus;
use crate::FocusedField;
use anyhow::{Context, Result, anyhow, bail};
use std::future::Future;
use std::time::Duration;

/// How far up from the field its page is looked for. The deepest sign-in pages (Instagram's) nest it some 30 deep.
const MAX_DEPTH: usize = 200;

/// What a focused control is, as far as signing in cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Password,
    /// Any other control that takes typed text.
    Text,
    Other,
}

/// One control of the accessibility tree.
pub(super) trait Node: Sized {
    /// Marked as focused by its app, which may be more than one control of a window.
    async fn focused(&self) -> bool;
    /// `None` when the app doesn't say.
    async fn kind(&self) -> Option<Kind>;
    async fn children(&self) -> Vec<Self>;
    /// The control around it, `None` for the one at the top. Fails when that can't be read.
    async fn parent(&self) -> Result<Option<Self>>;
    /// The address of the web page this control is, `None` when it's no page. Fails when that can't be read, and for a
    /// page that doesn't say its address.
    async fn page(&self) -> Result<Option<String>>;
}

/// The focused text field of `window`, `app`'s active window: whether it's a password field, and the
/// web page it sits in. No such field, or a page that can't be told, fails.
pub(super) async fn field_in<N: Node>(app: String, window: N) -> Result<FocusedField> {
    let (kind, control) = focus::field(window).await?;
    let page = page_around(control).await.context("can't tell which web page the focused field is in")?;
    Ok(FocusedField { app, pid: None, pages: page.into_iter().collect(), secure: kind == Kind::Password })
}

/// `read`, failing too when the app doesn't answer within `limit`.
pub(super) async fn within(limit: Duration, read: impl Future<Output = Result<FocusedField>>) -> Result<FocusedField> {
    let read = tokio::time::timeout(limit, read)
        .await
        .unwrap_or_else(|_| Err(anyhow!("the app in front didn't answer in time")));
    read.context("Couldn't read the focused field")
}

/// The address of the nearest web page around `control`, `None` when it sits in none. Every control on the way up is
/// asked, whatever its role, and one that can't be read fails: passing over a page would name the one around it.
async fn page_around<N: Node>(mut control: N) -> Result<Option<String>> {
    for _ in 0..MAX_DEPTH {
        if let Some(address) = control.page().await? {
            return Ok(Some(address));
        }
        let Some(parent) = control.parent().await? else { return Ok(None) };
        control = parent;
    }
    bail!("it sits too deep in its window")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use anyhow::ensure;
    use std::sync::Arc;

    const PAGE: &str = "https://github.com/login";

    /// A fake tree: each control's kind, focus, page address and parent, by index. An empty address can't be read, nor
    /// can a parent that isn't there.
    type Tree = Vec<(Kind, bool, Option<&'static str>, Option<usize>)>;

    /// One of its controls, by index, and the one that doesn't say what it is.
    #[derive(Clone)]
    pub(in crate::atspi) struct Fake(Arc<Tree>, usize, Option<usize>);

    /// The first control of a fake tree, its window.
    pub(in crate::atspi) fn fake(tree: Tree) -> Fake {
        Fake(Arc::new(tree), 0, None)
    }

    impl Fake {
        pub(in crate::atspi) fn silent(self, control: usize) -> Self {
            Self(self.0, self.1, Some(control))
        }

        fn at(&self, control: usize) -> Self {
            Self(self.0.clone(), control, self.2)
        }
    }

    #[expect(clippy::unused_async_trait_impl, reason = "the fake tree answers at once; `Node` is async for AT-SPI")]
    impl Node for Fake {
        async fn focused(&self) -> bool {
            self.0[self.1].1
        }
        async fn kind(&self) -> Option<Kind> {
            (self.2 != Some(self.1)).then(|| self.0[self.1].0)
        }
        async fn children(&self) -> Vec<Self> {
            let all = &self.0;
            (0..all.len()).filter(|&i| all[i].3 == Some(self.1)).map(|i| self.at(i)).collect()
        }
        async fn parent(&self) -> Result<Option<Self>> {
            let parent = self.0[self.1].3;
            ensure!(parent.is_none_or(|i| i < self.0.len()), "no such control");
            Ok(parent.map(|i| self.at(i)))
        }
        async fn page(&self) -> Result<Option<String>> {
            let address = self.0[self.1].2;
            ensure!(address != Some(""), "the web page doesn't say its address");
            Ok(address.map(str::to_owned))
        }
    }

    async fn read(tree: Tree) -> Result<FocusedField> {
        field_in("firefox".into(), fake(tree)).await
    }

    #[tokio::test]
    async fn the_focused_password_field_in_a_page_is_read_with_its_address() {
        let field = read(vec![
            (Kind::Other, false, None, None),
            (Kind::Other, false, Some(PAGE), Some(0)),
            (Kind::Other, false, None, Some(1)),
            (Kind::Password, true, None, Some(1)),
        ])
        .await
        .unwrap();
        assert_eq!((field.app.as_str(), field.secure), ("firefox", true));
        assert_eq!(field.pages, [PAGE]);
        let outside =
            read(vec![(Kind::Other, false, None, None), (Kind::Password, true, None, Some(0))]).await.unwrap();
        assert!(outside.pages.is_empty() && outside.secure, "an app's own field sits in no page");
    }

    #[tokio::test]
    async fn a_toolbar_marked_focused_too_doesnt_hide_the_pages_field() {
        let field = read(vec![
            (Kind::Other, false, None, None),
            (Kind::Other, true, None, Some(0)),
            (Kind::Other, false, Some(PAGE), Some(0)),
            (Kind::Password, true, None, Some(2)),
        ])
        .await
        .unwrap();
        assert_eq!(field.pages, [PAGE]);
        assert!(field.secure);
    }

    #[tokio::test]
    async fn no_focused_control_refuses() {
        let error = read(vec![(Kind::Other, false, None, None), (Kind::Password, false, None, Some(0))]).await;
        assert!(format!("{:#}", error.unwrap_err()).contains("has focus"));
    }

    /// A field in a frame at `address`, that calls itself a text field, inside a page of another site.
    async fn read_in_frame(address: &'static str) -> Result<FocusedField> {
        read(vec![
            (Kind::Other, false, None, None),
            (Kind::Other, false, Some(PAGE), Some(0)),
            (Kind::Text, false, Some(address), Some(1)),
            (Kind::Password, true, None, Some(2)),
        ])
        .await
    }

    #[tokio::test]
    async fn the_nearest_page_counts_whatever_kind_of_control_it_is() {
        assert_eq!(read_in_frame("https://pay.example/card").await.unwrap().pages, ["https://pay.example/card"]);
        let error = read_in_frame("").await.unwrap_err();
        assert!(format!("{error:#}").contains("doesn't say its address"), "not the page around it: {error:#}");
    }

    #[tokio::test]
    async fn a_control_that_doesnt_say_whats_around_it_isnt_the_top() {
        let window = |parent| read(vec![(Kind::Other, false, None, parent), (Kind::Password, true, None, Some(0))]);
        assert_eq!(window(None).await.unwrap().pages, Vec::<String>::new());
        assert!(window(Some(9)).await.is_err());
    }

    #[tokio::test]
    async fn a_field_nested_too_deep_refuses() {
        // The field `depth` levels down in the page, each control inside the one before.
        let nested = |depth: usize| {
            let mut tree = vec![(Kind::Other, false, Some(PAGE), None)];
            tree.extend((1..depth).map(|i| (Kind::Other, false, None, Some(i - 1))));
            tree.push((Kind::Password, true, None, Some(depth - 1)));
            read(tree)
        };
        assert_eq!(nested(MAX_DEPTH - 1).await.unwrap().pages, [PAGE]);
        let error = nested(MAX_DEPTH).await.unwrap_err();
        assert!(format!("{error:#}").contains("too deep"), "{error:#}");
    }

    #[tokio::test]
    async fn an_app_that_doesnt_answer_cant_be_read() {
        let refused = within(Duration::from_millis(20), std::future::pending()).await.unwrap_err();
        assert!(format!("{refused:#}").contains("didn't answer"));
        let failed = within(Duration::from_secs(5), async { bail!("AT-SPI isn't running") }).await.unwrap_err();
        assert_eq!(format!("{failed:#}"), "Couldn't read the focused field: AT-SPI isn't running");
    }
}
