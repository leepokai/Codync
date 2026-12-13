//! How `type_login` on Linux reads the focused field from the active window's accessibility tree,
//! apart from AT-SPI itself (`focus_linux.rs` implements [`Node`] over it), so its refusals are
//! tested against a fake tree.

use super::login::{Field, Outcome, Refused};
use anyhow::{Context, Result, anyhow, bail};
use std::future::Future;
use std::time::Duration;

/// The most controls looked at to find the focused one.
const MAX_NODES: usize = 600;
/// Further from the window than any real page nests its controls.
const MAX_DEPTH: usize = 60;

/// What a control is, as far as signing in cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Password,
    WebPage,
    Other,
}

/// One control of the accessibility tree.
pub(super) trait Node: Sized {
    async fn focused(&self) -> bool;
    /// `None` when the app doesn't say.
    async fn kind(&self) -> Option<Kind>;
    async fn children(&self) -> Vec<Self>;
    async fn parent(&self) -> Option<Self>;
    /// The address of the web page this control is (asked only of a [`Kind::WebPage`]).
    async fn page_url(&self) -> Result<String>;
}

/// The focused control of `window`, `app`'s active window: whether it's a password field, and the
/// web page it sits in. No focused control, or a page that doesn't say its address, refuses.
pub(super) async fn field_in<N: Node>(app: String, window: N) -> Result<Field> {
    let mut budget = MAX_NODES;
    let control = Box::pin(find_focused(window, &mut budget)).await.context("no control has focus")?;
    let secure = control.kind().await == Some(Kind::Password);
    let pages = page_around(control).await?.into_iter().collect();
    Ok(Field { app, pid: None, pages, secure })
}

/// `read`, refused as unreadable when it fails or the app doesn't answer within `limit`.
pub(super) async fn within(limit: Duration, read: impl Future<Output = Result<Field>>) -> Result<Field, Refused> {
    let read =
        tokio::time::timeout(limit, read).await.unwrap_or_else(|_| Err(anyhow!("the focused app didn't answer")));
    read.map_err(|e| Outcome::Unreadable.refused(e.context("Couldn't read the focused field")))
}

/// The address of the nearest web page around `control`, if it sits in one.
async fn page_around<N: Node>(mut control: N) -> Result<Option<String>> {
    for _ in 0..MAX_DEPTH {
        if control.kind().await == Some(Kind::WebPage) {
            let url = control.page_url().await?;
            if url.is_empty() {
                bail!("the web page doesn't say its address");
            }
            return Ok(Some(url));
        }
        let Some(parent) = control.parent().await else { return Ok(None) };
        control = parent;
    }
    Ok(None)
}

async fn find_focused<N: Node>(el: N, budget: &mut usize) -> Option<N> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    if el.focused().await {
        return Some(el);
    }
    for child in el.children().await {
        if let Some(found) = Box::pin(find_focused(child, budget)).await {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A fake tree: each control's kind, focus, page address and parent, by index.
    struct Tree(Vec<(Kind, bool, Option<&'static str>, Option<usize>)>);

    #[derive(Clone)]
    struct Fake(Arc<Tree>, usize);

    #[expect(clippy::unused_async_trait_impl, reason = "the fake tree answers at once; `Node` is async for AT-SPI")]
    impl Node for Fake {
        async fn focused(&self) -> bool {
            self.0.0[self.1].1
        }
        async fn kind(&self) -> Option<Kind> {
            Some(self.0.0[self.1].0)
        }
        async fn children(&self) -> Vec<Self> {
            let all = &self.0.0;
            (0..all.len()).filter(|&i| all[i].3 == Some(self.1)).map(|i| Fake(self.0.clone(), i)).collect()
        }
        async fn parent(&self) -> Option<Self> {
            self.0.0[self.1].3.map(|i| Fake(self.0.clone(), i))
        }
        async fn page_url(&self) -> Result<String> {
            self.0.0[self.1].2.map(str::to_owned).context("no Document interface")
        }
    }

    async fn read(tree: Vec<(Kind, bool, Option<&'static str>, Option<usize>)>) -> Result<Field> {
        field_in("firefox".into(), Fake(Arc::new(Tree(tree)), 0)).await
    }

    #[tokio::test]
    async fn the_focused_password_field_in_a_page_is_read_with_its_address() {
        let field = read(vec![
            (Kind::Other, false, None, None),
            (Kind::WebPage, false, Some("https://github.com/login"), Some(0)),
            (Kind::Other, false, None, Some(1)),
            (Kind::Password, true, None, Some(1)),
        ])
        .await
        .unwrap();
        assert_eq!((field.app.as_str(), field.secure), ("firefox", true));
        assert_eq!(field.pages, ["https://github.com/login"]);
        let outside = read(vec![(Kind::Other, false, None, None), (Kind::Other, true, None, Some(0))]).await.unwrap();
        assert!(outside.pages.is_empty() && !outside.secure, "an app's own field sits in no page");
    }

    #[tokio::test]
    async fn no_focused_control_refuses() {
        let error = read(vec![(Kind::Other, false, None, None), (Kind::Password, false, None, Some(0))]).await;
        assert!(format!("{:#}", error.unwrap_err()).contains("no control has focus"));
    }

    #[tokio::test]
    async fn a_web_page_without_an_address_refuses() {
        for url in [Some(""), None] {
            let error = read(vec![(Kind::WebPage, false, url, None), (Kind::Password, true, None, Some(0))]).await;
            assert!(error.is_err(), "{url:?}: a page that can't be checked gets nothing");
        }
    }

    #[tokio::test]
    async fn an_app_that_doesnt_answer_is_refused_as_unreadable() {
        let refused = within(Duration::from_millis(20), std::future::pending()).await.unwrap_err();
        assert_eq!(refused.outcome, Outcome::Unreadable);
        assert!(format!("{:#}", refused.error).contains("didn't answer"));
        let failed = within(Duration::from_secs(5), async { bail!("AT-SPI isn't running") }).await.unwrap_err();
        assert_eq!(failed.outcome, Outcome::Unreadable);
    }
}
