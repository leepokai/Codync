//! Saved sign-ins for websites and apps. A bot asks for one with `request_login` (a
//! secure card the user fills in), then `type_login` types it into the focused field;
//! the password reaches the screen, never the bot. Stored encrypted in the vault.
use crate::store::Store;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SLOT: &str = "logins";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    pub id: String,
    /// A domain (`github.com`) or an app name (`Slack`).
    pub site: String,
    #[serde(default)]
    pub username: String,
    /// The password, or an `op://` reference resolved when it's typed.
    pub password: String,
}

impl Login {
    /// Everything but the password.
    pub fn public(&self) -> Value {
        json!({"id": self.id, "site": self.site, "username": self.username})
    }
}

pub fn all(store: &Store) -> Result<Vec<Login>> {
    Ok(match super::vault::read(store, SLOT)? {
        Some(s) if !s.is_empty() => serde_json::from_str(&s)?,
        _ => vec![],
    })
}

fn save_all(store: &Store, items: &[Login]) -> Result<()> {
    super::vault::write(store, SLOT, &serde_json::to_string(items)?)
}

pub fn get(store: &Store, id: &str) -> Result<Login> {
    all(store)?
        .into_iter()
        .find(|l| l.id == id)
        .ok_or_else(|| anyhow!("No saved login `{id}`; ask for one with request_login"))
}

pub fn list(store: &Store) -> Result<Value> {
    Ok(json!({"items": all(store)?.iter().map(Login::public).collect::<Vec<_>>()}))
}

/// `https://www.GitHub.com/login` → `github.com`; an app name stays as typed.
pub fn normalize_site(site: &str) -> String {
    let s = site.trim();
    let s = s.split_once("://").map_or(s, |(_, rest)| rest);
    let s = s.split(['/', '?', '#']).next().unwrap_or(s);
    let s = s.rsplit_once('@').map_or(s, |(_, host)| host);
    s.strip_prefix("www.").unwrap_or(s).to_lowercase()
}

/// Saves a login, replacing the one for the same site and username.
pub fn save(store: &Store, site: &str, username: &str, password: &str) -> Result<Login> {
    let site = normalize_site(site);
    if site.is_empty() || site.len() > 200 {
        bail!("Give the website or app this login is for");
    }
    if password.is_empty() || password.len() > 4096 || username.len() > 512 {
        bail!("Invalid password");
    }
    let mut items = all(store)?;
    let username = username.trim().to_owned();
    let login = if let Some(l) = items.iter_mut().find(|l| l.site == site && l.username == username) {
        password.clone_into(&mut l.password);
        l.clone()
    } else {
        let taken: Vec<String> = items.iter().map(|l| l.id.clone()).collect();
        let l = Login { id: super::unique_id(&site, &taken), site, username, password: password.to_owned() };
        items.push(l.clone());
        l
    };
    save_all(store, &items)?;
    Ok(login)
}

pub fn remove(store: &Store, id: &str) -> Result<()> {
    let mut items = all(store)?;
    items.retain(|l| l.id != id);
    save_all(store, &items)
}

/// Whether a login is a website's (`github.com`, `localhost:3000`), not an app's (`slack`).
pub fn is_website(site: &str) -> bool {
    site.contains('.') || host_and_port(site).1.is_some()
}

/// `10.0.0.1:8006` → `10.0.0.1` and 8006; no port when the site names none.
fn host_and_port(site: &str) -> (&str, Option<u16>) {
    site.rsplit_once(':').and_then(|(host, port)| Some((host, Some(port.parse().ok()?)))).unwrap_or((site, None))
}

/// Whether the focused window belongs to the login's site: a website's page, whose host is the site or one of its
/// subdomains (on the site's port, when it names one), or the app of that name. A website's login goes into its pages
/// only, whatever the app is called.
pub fn matches(site: &str, url: Option<&str>, app: &str) -> bool {
    let by_app = !is_website(site) && !app.is_empty() && app.eq_ignore_ascii_case(site);
    let Some(url) = url.filter(|url| !url.is_empty()) else { return by_app };
    // Parsed as a browser would: the site's name elsewhere in the address (a path, a fragment, a
    // `data:` page's content, a user name) is not the page's host.
    let Ok(page) = url::Url::parse(url) else { return false };
    match page.host_str() {
        Some(host) => {
            let (site, port) = host_and_port(site);
            // An international name as the address spells it (`bücher.de` → `xn--bcher-kva.de`).
            let site = url::Host::parse(site).map_or_else(|_| site.to_owned(), |h| h.to_string());
            (host == site || host.ends_with(&format!(".{site}")))
                && port.is_none_or(|port| page.port_or_known_default() == Some(port))
        }
        // An app's own files are judged by the app; any other page without a host (`data:`,
        // `about:`) is anyone's.
        None => page.scheme() == "file" && by_app,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_normalize() {
        assert_eq!(normalize_site("https://www.GitHub.com/login?x=1"), "github.com");
        assert_eq!(normalize_site("Slack"), "slack");
        assert_eq!(normalize_site("https://user@accounts.google.com"), "accounts.google.com");
    }

    #[test]
    fn only_the_right_site_matches() {
        assert!(matches("github.com", Some("https://github.com/login"), "Safari"));
        assert!(matches("google.com", Some("https://accounts.google.com/signin"), "Chrome"));
        assert!(!matches("github.com", Some("https://github.com.evil.io/login"), "Safari"));
        assert!(!matches("github.com", Some("https://notgithub.com/"), "Safari"));
        assert!(matches("slack", None, "Slack"));
        assert!(!matches("github.com", None, "Terminal"));
        // A page URL wins over the app name.
        assert!(!matches("safari", Some("https://evil.io"), "Safari"));
    }

    #[test]
    fn a_site_named_inside_another_pages_address_does_not_match() {
        // A popup or frame a foreign page wrote, a `data:` page, and the site as a path or a user name.
        for page in [
            "about:blank#https://github.com/",
            "data:text/html,<input type=password><!--https://github.com/-->",
            "https://evil.io/https://github.com/",
            "https://github.com@evil.io/",
            "https://evil.io\\@github.com/",
        ] {
            assert!(!matches("github.com", Some(page), "msedge"), "{page}");
        }
        assert!(matches("github.com", Some("https://user@www.GitHub.com:443/login#x"), "msedge"));
        // An app's own files are judged by the app; other pages without a host never are.
        assert!(matches("obsidian", Some("file:///C:/app/index.html"), "Obsidian"));
        for page in ["data:text/html,<input type=password>", "about:blank", "not an address"] {
            assert!(!matches("slack", Some(page), "Slack"), "{page}");
        }
    }

    #[test]
    fn a_websites_login_belongs_in_its_pages_only() {
        assert!(matches("zoom.us", Some("https://zoom.us/signin"), "zoom.us"));
        assert!(!matches("zoom.us", None, "zoom.us"), "the app's own window");
        assert!(!matches("zoom.us", Some("file:///app/sign-in.html"), "zoom.us"), "the app's own files");
    }

    #[test]
    fn a_site_with_a_port_matches_its_pages_on_that_port() {
        assert!(matches("10.0.0.1:8006", Some("https://10.0.0.1:8006/#v1:0"), "firefox"));
        assert!(matches("localhost:3000", Some("http://localhost:3000/login"), "firefox"));
        assert!(matches("github.com:443", Some("https://github.com/login"), "firefox"), "the port https has unsaid");
        for page in ["https://10.0.0.1/", "https://10.0.0.1:8007/", "https://10.0.0.2:8006/"] {
            assert!(!matches("10.0.0.1:8006", Some(page), "firefox"), "{page}");
        }
        assert!(matches("10.0.0.1", Some("https://10.0.0.1:8006/"), "firefox"), "a site without one takes any");
        assert!(!matches("localhost:3000", None, "localhost:3000"), "an app of that name");
    }

    #[test]
    fn an_international_site_matches_its_page() {
        assert!(matches("bücher.de", Some("https://www.bücher.de/login"), "msedge"));
        assert!(matches("bücher.de", Some("https://xn--bcher-kva.de/"), "msedge"));
        assert!(!matches("bücher.de", Some("https://bucher.de/"), "msedge"));
    }
}
