//! The token a sandboxed session's Codync MCP servers call the host with, instead of `~/.codync/token` (hidden in
//! the sandbox): bound to one bot and only the calls those servers make. Derived from the host's own token, so it
//! survives a host restart (an agent kept by its shim keeps working) and nothing is stored.
//!
//! The agent can read it (it is in its servers' environment); with it, it can only do what its servers do anyway.

use hmac::{KeyInit as _, Mac as _};

/// The variable Codync's MCP servers read it from.
pub(crate) const ENV: &str = "CODYNC_TOKEN";

const PREFIX: &str = "sbx1";
/// The one kind of token there is yet: a plan thread's.
const KIND: &str = "plan";

/// What a token allows: a plan thread's servers' calls, as that thread. The host refuses a plan thread the writes
/// among them on its own (`edit_memory`, the computer's actions); `chat::work` keeps its `chat` tools to the plan
/// tools.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Grant {
    pub(crate) bot: String,
}

impl Grant {
    /// Whether it may call host method `method`.
    pub(crate) fn allows(method: &str) -> bool {
        matches!(method, "chatCall" | "memoryCall" | "computerCall" | "computerTools")
    }
}

/// The token for `grant`, made from the host's `secret`.
pub(crate) fn token_for(secret: &str, grant: &Grant) -> String {
    format!("{PREFIX}.{KIND}.{}.{}", grant.bot, sign(secret, grant))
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
    if kind != KIND {
        return None;
    }
    let grant = Grant { bot: bot.to_owned() };
    crate::remote::crypto::ct_eq(sign(secret, &grant).as_bytes(), mac.as_bytes()).then_some(grant)
}

fn sign(secret: &str, grant: &Grant) -> String {
    let mut mac =
        hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(format!("codync-sandbox\0{KIND}\0{}", grant.bot).as_bytes());
    crate::chat::files::digest_hex(&mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_names_its_grant_and_nothing_else_passes() {
        let plan = Grant { bot: "thread-1".into() };
        let token = token_for("secret", &plan);
        assert_eq!(check("secret", &token), Some(plan.clone()));
        assert_eq!(check("other", &token), None, "another host's");
        assert_eq!(check("secret", &token.replace("plan", "bot")), None, "another kind");
        assert_eq!(check("secret", &token.replace("thread-1", "b1")), None, "nor its bot changed");
        assert_eq!(check("secret", "secret"), None);
        assert!(Grant::allows("chatCall") && Grant::allows("memoryCall"));
        assert!(!Grant::allows("updateBot") && !Grant::allows("teamCall") && !Grant::allows("connectorCall"));
    }
}
