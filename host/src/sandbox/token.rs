//! The token a sandboxed session's Codync MCP servers call the host with, instead of `~/.codync/token` (hidden in
//! the sandbox): bound to one bot and only the calls those servers make. Derived from the host's own token, so it
//! survives a host restart (an agent kept by its shim keeps working) and nothing is stored.
//!
//! The agent can read it (it is in its servers' environment); with it, it can only do what its servers do anyway.

use hmac::{KeyInit as _, Mac as _};

/// The variable Codync's MCP servers read it from.
pub(crate) const ENV: &str = "CODYNC_TOKEN";

const PREFIX: &str = "sbx1";

/// Whose servers a token is for, which decides the host methods it may call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A plan thread's or a side question's: the read-only sessions.
    Plan,
    /// An outside app's thread below Allow (`Profile::AppThread`).
    App,
    /// A bot's whose user turned Codync's sandbox on (`Profile::Bot`), and its threads'.
    Bot,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::App => "app",
            Self::Bot => "bot",
        }
    }

    fn of_word(word: &str) -> Option<Self> {
        [Self::Plan, Self::App, Self::Bot].into_iter().find(|kind| kind.word() == word)
    }
}

/// What a token allows: its session's servers' calls, as that session. The host refuses a plan thread the writes
/// among them on its own (`edit_memory`, the computer's actions); `chat::work` keeps its `chat` tools to the plan
/// tools. An app's thread runs under a ceiling (`Ceilings::check_tool`), which holds its `chat` and `memory` calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Grant {
    pub(crate) bot: String,
    pub(crate) kind: Kind,
}

impl Grant {
    /// Whether it may call host method `method`: only those of the servers its session gets
    /// (`Actor::mcp_servers`), never another bot's or the user's own (`updateBot`, `agentCall`). An app's thread
    /// calls `teamCall` as its app (`chat::team::app_call`).
    pub(crate) fn allows(&self, method: &str) -> bool {
        // `mcpListing`: what the bot's chat got from a connector or project server, which its session lists in its place.
        // `awaitAction`: what one of its own calls did, after the host restarted under it.
        let servers = matches!(
            method,
            "chatCall" | "memoryCall" | "computerCall" | "computerTools" | "browserCall" | "mcpListing" | "awaitAction"
        );
        match self.kind {
            // It only reads on the user's other computers (`remote_work::home`); an app's thread, which lists those tools
            // as its bot's chat does, reaches none of them.
            Kind::Plan => servers || method == "remoteCall",
            Kind::App => servers || matches!(method, "workflowCall" | "teamCall"),
            // Every server a bot's session may get, and what their processes report. Never `updateBot` or
            // `setBotSandbox`: its Sandbox setting is the user's, and what `manageCall` may change is checked there.
            Kind::Bot => {
                servers
                    || Self::names_connector(method)
                    || matches!(
                        method,
                        "remoteCall"
                            | "mcpListed"
                            | "workflowCall"
                            | "teamCall"
                            | "routineCall"
                            | "manageCall"
                            | "connectorCall"
                            | "composioCall"
                            | "projectMcpFailed"
                            | "track"
                    )
            }
        }
    }

    /// Whether `method` acts on the connector its `id` names, reading its credentials among them: for one of the bot's
    /// own only (`api::http::scoped`).
    pub(crate) fn names_connector(method: &str) -> bool {
        matches!(
            method,
            "connectorRuntime" | "connectorTarget" | "connectorHealth" | "connectorFailed" | "connectorRan"
        )
    }
}

/// The token for `grant`, made from the host's `secret`.
pub(crate) fn token_for(secret: &str, grant: &Grant) -> String {
    format!("{PREFIX}.{}.{}.{}", grant.kind.word(), grant.bot, sign(secret, grant))
}

/// The grant `given` carries, when it is a token [`token_for`] made from `secret`.
pub(crate) fn check(secret: &str, given: &str) -> Option<Grant> {
    let mut parts = given.splitn(4, '.');
    let (Some(PREFIX), Some(kind), Some(bot), Some(mac)) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if bot.is_empty() || secret.is_empty() {
        return None;
    }
    let grant = Grant { bot: bot.to_owned(), kind: Kind::of_word(kind)? };
    crate::remote::crypto::ct_eq(sign(secret, &grant).as_bytes(), mac.as_bytes()).then_some(grant)
}

fn sign(secret: &str, grant: &Grant) -> String {
    let mut mac =
        hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(format!("codync-sandbox\0{}\0{}", grant.kind.word(), grant.bot).as_bytes());
    crate::chat::files::digest_hex(&mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_names_its_grant_and_nothing_else_passes() {
        let plan = Grant { bot: "thread-1".into(), kind: Kind::Plan };
        let token = token_for("secret", &plan);
        assert_eq!(check("secret", &token), Some(plan.clone()));
        assert_eq!(check("other", &token), None, "another host's");
        assert_eq!(check("secret", &token.replace("plan", "bot")), None, "another kind");
        assert_eq!(check("secret", &token.replace("plan", "root")), None, "no such kind");
        assert_eq!(check("secret", &token.replace("thread-1", "b1")), None, "nor its bot changed");
        assert_eq!(check("secret", "secret"), None);
        assert!(plan.allows("chatCall") && plan.allows("memoryCall"));
        assert!(!plan.allows("updateBot") && !plan.allows("teamCall") && !plan.allows("connectorCall"));
        assert!(!plan.allows("workflowCall") && plan.allows("remoteCall"));
        // A connector's keys and target are the host's to give, never a sandboxed session's to read; what it lists
        // (`mcp::listed`) it may.
        for kind in [Kind::Plan, Kind::App] {
            let grant = Grant { bot: "thread-1".into(), kind };
            for method in ["connectorRuntime", "connectorTarget", "composioCall", "mcpListed", "connectorFailed"] {
                assert!(!grant.allows(method), "{method}");
            }
            assert!(grant.allows("mcpListing"));
        }
    }

    #[test]
    fn an_app_threads_token_calls_only_its_own_servers() {
        let app = Grant { bot: "thread-2".into(), kind: Kind::App };
        let token = token_for("secret", &app);
        assert_eq!(check("secret", &token), Some(app.clone()));
        let as_plan = token.replacen(".app.", ".plan.", 1);
        assert_eq!(check("secret", &as_plan), None, "its kind is signed");
        assert!(app.allows("chatCall") && app.allows("workflowCall") && app.allows("teamCall"));
        for method in ["agentCall", "networkHook", "manageCall", "updateBot", "setAccessRules", "remoteCall"] {
            assert!(!app.allows(method), "{method}");
        }
    }

    /// What another computer's bots may do here, its sandbox included, is the user's: no session's token sets it.
    #[test]
    fn no_sandboxed_token_changes_a_remote_grant_or_a_bots_settings() {
        for kind in [Kind::Plan, Kind::App, Kind::Bot] {
            let grant = Grant { bot: "b1".into(), kind };
            for method in
                ["setRemoteGrants", "setBotComputer", "remoteGrants", "setBotSandbox", "updateBot", "createBot"]
            {
                assert!(!grant.allows(method), "{method}");
            }
        }
    }
}
