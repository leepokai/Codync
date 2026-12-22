//! Where an agent connects to work at all: its model and its sign-in, for an app that limits the network of the
//! process it runs in. What isn't here only means the app asks its user, or refuses.
//!
//! Hosts are patterns: `example.com` that host, `*.example.com` its subdomains, `*-x.example.com` those ending so. `<region>` stands
//! for the name of an AWS region and nothing else: `<bucket>.s3.amazonaws.com` is anyone's.

use crate::user_config::{json_file, opencode_configs, var};
use serde_json::Value;
use std::path::Path;

/// What agent `backend` reaches by itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Its model and sign-in, as patterns.
    pub hosts: Vec<&'static str>,
    /// Its telemetry and crash reports: it works without them, so they are nothing to ask anyone about.
    pub telemetry: Vec<&'static str>,
    /// The endpoints the user set in place of its provider's (`ANTHROPIC_BASE_URL`, a provider's `base_url`).
    pub endpoints: Vec<Endpoint>,
}

/// A server the user named: a gateway, a model on this computer or in the local network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// Lowercase, without brackets for an IPv6 address.
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    fn of(url: &str) -> Option<Self> {
        let url = url::Url::parse(url.trim()).ok()?;
        let host = url.host_str()?.trim_matches(['[', ']']).to_ascii_lowercase();
        Some(Self { host, port: url.port_or_known_default()? })
    }
}

const ANTHROPIC: &[&str] = &[
    "api.anthropic.com",
    "platform.claude.com",
    "console.anthropic.com",
    "claude.ai",
    "mcp-proxy.anthropic.com",
    "statsig.anthropic.com",
];
const OPENAI: &[&str] = &["api.openai.com", "chatgpt.com", "ab.chatgpt.com", "auth.openai.com"];
const GOOGLE: &[&str] = &[
    "generativelanguage.googleapis.com",
    "cloudcode-pa.googleapis.com",
    "*-cloudcode-pa.googleapis.com",
    "oauth2.googleapis.com",
    "accounts.google.com",
];
const GITHUB_COPILOT: &[&str] = &["*.githubcopilot.com", "api.github.com"];
const XAI: &[&str] = &["api.x.ai", "auth.x.ai", "accounts.x.ai", "cli-chat-proxy.grok.com"];
const QWEN: &[&str] = &[
    "chat.qwen.ai",
    "portal.qwen.ai",
    "dashscope.aliyuncs.com",
    "dashscope-intl.aliyuncs.com",
    "*.dashscope.aliyuncs.com",
];
const KIMI: &[&str] = &["api.kimi.com", "auth.kimi.com", "api.moonshot.ai", "api.moonshot.cn"];
/// For the agents that run on whichever provider the user picks, beside the ones above.
const OTHER_PROVIDERS: &[&str] = &[
    "openrouter.ai",
    "api.deepseek.com",
    "api.mistral.ai",
    "api.groq.com",
    "api.z.ai",
    "open.bigmodel.cn",
    "api.minimax.io",
    "api.minimaxi.com",
];

/// Claude Code's on Amazon Bedrock, and the sign-ins of its AWS credentials. Never all of `amazonaws.com`: anyone can
/// have a bucket or a server of their own there.
const BEDROCK: &[&str] = &[
    "bedrock.<region>.amazonaws.com",
    "bedrock-runtime.<region>.amazonaws.com",
    "bedrock-fips.<region>.amazonaws.com",
    "bedrock-runtime-fips.<region>.amazonaws.com",
    "sts.amazonaws.com",
    "sts.<region>.amazonaws.com",
    "oidc.<region>.amazonaws.com",
    "portal.sso.<region>.amazonaws.com",
];

const SENTRY: &str = "*.sentry.io";

/// The variables that name a model's endpoint, across agents.
const ENDPOINT_VARS: &[&str] = &[
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "OPENAI_BASE_URL",
    "OPENAI_API_BASE",
    "OPENAI_HOST",
    "AZURE_OPENAI_ENDPOINT",
    "GOOGLE_GEMINI_BASE_URL",
    "GEMINI_BASE_URL",
    "GOOGLE_VERTEX_BASE_URL",
    "CODE_ASSIST_ENDPOINT",
    "OLLAMA_HOST",
    "LM_STUDIO_BASE_URL",
    "OPENROUTER_BASE_URL",
    "OPENROUTER_HOST",
    "KIMI_BASE_URL",
    "COPILOT_PROVIDER_BASE_URL",
];

/// Blocking: where agent `backend`, started with launch environment `env`, connects to work.
pub fn reach(backend: &str, env: &[(String, String)]) -> Reach {
    let set = |key: &str| var(env, key).is_some_and(|v| v != Path::new("0") && v != Path::new("false"));
    let mut telemetry = vec![SENTRY];
    let hosts = match backend {
        "claude" => {
            telemetry.push("http-intake.logs.us5.datadoghq.com");
            let mut hosts = ANTHROPIC.to_vec();
            if set("CLAUDE_CODE_USE_BEDROCK") {
                hosts.extend(BEDROCK);
            }
            if set("CLAUDE_CODE_USE_VERTEX") {
                hosts.extend(["*-aiplatform.googleapis.com", "aiplatform.googleapis.com", "oauth2.googleapis.com"]);
            }
            if set("CLAUDE_CODE_USE_FOUNDRY") {
                hosts.extend(["*.services.ai.azure.com", "login.microsoftonline.com"]);
            }
            hosts
        }
        "codex" => OPENAI.to_vec(),
        "gemini" | "antigravity" => {
            telemetry.push("play.googleapis.com");
            let mut hosts = GOOGLE.to_vec();
            hosts.extend(["antigravity-unleash.goog", "*-aiplatform.googleapis.com", "aiplatform.googleapis.com"]);
            hosts
        }
        "copilot" => GITHUB_COPILOT.to_vec(),
        "cursor" => vec!["*.cursor.sh", "cursor.com", "*.cursor.com"],
        "grok" => XAI.to_vec(),
        "qwen" => QWEN.to_vec(),
        "kimi" => KIMI.to_vec(),
        "droid" => vec!["api.factory.ai", "app.factory.ai", "api.workos.com"],
        // The rest run on any provider; a gateway of the agent's own comes with it.
        other => {
            let own: &[&str] = match other {
                "opencode" => &["opencode.ai", "*.opencode.ai", "models.dev"],
                "kilo" => &["api.kilo.ai", "kilo.ai", "models.dev"],
                _ => &[],
            };
            [ANTHROPIC, OPENAI, GOOGLE, GITHUB_COPILOT, XAI, QWEN, KIMI, OTHER_PROVIDERS, own].concat()
        }
    };
    let mut urls: Vec<String> =
        ENDPOINT_VARS.iter().filter_map(|key| Some(var(env, key)?.to_string_lossy().into_owned())).collect();
    urls.extend(config_urls(backend, env));
    let mut endpoints: Vec<Endpoint> = Vec::new();
    for endpoint in urls.iter().filter_map(|url| Endpoint::of(url)) {
        if !endpoints.contains(&endpoint) {
            endpoints.push(endpoint);
        }
    }
    Reach { hosts, telemetry, endpoints }
}

/// The endpoints the user's own settings of agent `backend` name. A project's aren't read: its author isn't the user.
fn config_urls(backend: &str, env: &[(String, String)]) -> Vec<String> {
    let home = dirs::home_dir().unwrap_or_default();
    match backend {
        "claude" => {
            let folder = var(env, "CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
            let settings = json_file(&folder.join("settings.json")).unwrap_or_default();
            let named = ENDPOINT_VARS.iter().filter_map(|key| settings["env"][key].as_str());
            named.map(str::to_owned).collect()
        }
        "codex" => {
            let folder = var(env, "CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
            std::fs::read_to_string(folder.join("config.toml")).map(|text| codex_urls(&text)).unwrap_or_default()
        }
        "opencode" => {
            let named: Vec<String> = opencode_configs(env, None).flat_map(|config| opencode_urls(&config)).collect();
            named.iter().map(|url| filled(url, env)).collect()
        }
        _ => Vec::new(),
    }
}

/// The endpoints of the providers and models in one of OpenCode's configs: `providers`, and `provider`, the name and
/// shape OpenCode 1 gave them, which OpenCode 2 still reads. <https://opencode.ai/docs/providers#endpoint>
fn opencode_urls(config: &Value) -> Vec<String> {
    let each = |of: &Value| of.as_object().map(|of| of.values().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let mut urls = Vec::new();
    for provider in each(&config["providers"]) {
        urls.push(provider["settings"]["baseURL"].clone());
        urls.extend(each(&provider["models"]).iter().map(|model| model["settings"]["baseURL"].clone()));
    }
    for provider in each(&config["provider"]) {
        urls.extend([provider["options"]["baseURL"].clone(), provider["api"].clone()]);
        urls.extend(each(&provider["models"]).iter().map(|model| model["provider"]["api"].clone()));
    }
    urls.iter().filter_map(|url| url.as_str().map(str::to_owned)).collect()
}

/// `text` with each `{env:NAME}` as OpenCode started with `env` fills it in: the variable's value, empty when unset.
/// <https://opencode.ai/docs/config#variables>
fn filled(text: &str, env: &[(String, String)]) -> String {
    let mut parts = text.split("{env:");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        match part.split_once('}') {
            Some((name, rest)) => {
                out.push_str(&var(env, name).unwrap_or_default().to_string_lossy());
                out.push_str(rest);
            }
            None => out.extend(["{env:", part]),
        }
    }
    out
}

/// Every `base_url` of the Codex config `text`: its own and its providers'.
fn codex_urls(text: &str) -> Vec<String> {
    let Ok(config) = text.parse::<toml_edit::DocumentMut>() else { return Vec::new() };
    let own = ["openai_base_url", "chatgpt_base_url"].into_iter().filter_map(|key| config.get(key)?.as_str());
    let providers = config.get("model_providers").and_then(|p| p.as_table_like());
    let theirs = providers.into_iter().flat_map(|p| p.iter()).filter_map(|(_, p)| p.get("base_url")?.as_str());
    own.chain(theirs).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_endpoint_of_the_users_comes_with_its_port() {
        assert_eq!(
            Endpoint::of("https://gw.corp.example/v1"),
            Some(Endpoint { host: "gw.corp.example".into(), port: 443 })
        );
        assert_eq!(Endpoint::of("http://[::1]:4000"), Some(Endpoint { host: "::1".into(), port: 4000 }));
        assert_eq!(Endpoint::of("0.0.0.0"), None, "no URL");
        let env = [("ANTHROPIC_BASE_URL".to_owned(), "http://127.0.0.1:4000".to_owned())];
        let reach = reach("claude", &env);
        assert!(reach.endpoints.contains(&Endpoint { host: "127.0.0.1".into(), port: 4000 }));
    }

    #[test]
    fn codexs_providers_are_read_from_its_config() {
        let text = "model_provider = \"gw\"\n[model_providers.gw]\nbase_url = \"http://10.0.0.2:8000/v1\"\n\
            [model_providers.x]\nname = \"no url\"\n";
        assert_eq!(codex_urls(text), ["http://10.0.0.2:8000/v1"]);
        assert_eq!(codex_urls("not = [toml"), Vec::<String>::new());
    }

    #[test]
    fn opencodes_providers_are_read_from_its_config_in_either_shape() {
        let dir = std::env::temp_dir().join(format!("codync-agent-endpoints-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("opencode")).expect("dir");
        let env = [
            ("XDG_CONFIG_HOME".to_owned(), dir.to_string_lossy().into_owned()),
            ("MODEL_SERVER".to_owned(), "http://192.168.1.20:8000".to_owned()),
        ];
        let named = |config: Value| {
            std::fs::write(dir.join("opencode/opencode.json"), config.to_string()).expect("write");
            config_urls("opencode", &env)
        };
        let now = json!({"providers": {
            "ollama": {"settings": {"baseURL": "http://localhost:11434/v1"}, "models": {
                "far": {"settings": {"baseURL": "https://gw.corp.example/v1"}}, "near": {},
            }},
            "lan": {"settings": {"baseURL": "{env:MODEL_SERVER}/v1"}},
            "unset": {"settings": {"baseURL": "{env:CODYNC_TEST_UNSET}"}},
            "anthropic": {"settings": {"cache": {"ttl": "5m"}}},
        }});
        let mut urls = named(now.clone());
        urls.sort_unstable();
        let theirs = ["", "http://192.168.1.20:8000/v1", "http://localhost:11434/v1", "https://gw.corp.example/v1"];
        assert_eq!(urls, theirs);
        let before = json!({"provider": {
            "ollama": {"options": {"baseURL": "http://localhost:11434/v1"}},
            "gw": {"api": "https://gw.corp.example/v1", "models": {"x": {"provider": {"api": "http://[::1]:4000"}}}},
        }});
        let mut urls = named(before);
        urls.sort_unstable();
        assert_eq!(urls, ["http://[::1]:4000", "http://localhost:11434/v1", "https://gw.corp.example/v1"]);

        // Only what the user named opens: each with its own port, and an unset variable names nothing.
        named(now);
        let mut open: Vec<_> = reach("opencode", &env).endpoints.into_iter().map(|e| (e.host, e.port)).collect();
        open.retain(|(host, _)| ["localhost", "192.168.1.20", "gw.corp.example", ""].contains(&host.as_str()));
        open.sort_unstable();
        let theirs = [("192.168.1.20", 8000), ("gw.corp.example", 443), ("localhost", 11434)];
        assert_eq!(open, theirs.map(|(host, port)| (host.to_owned(), port)));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn a_variable_is_filled_in_where_the_url_names_it() {
        let env = [("GW".to_owned(), "gw.corp.example".to_owned())];
        assert_eq!(filled("https://{env:GW}/v1", &env), "https://gw.corp.example/v1");
        assert_eq!(filled("https://{env:GW", &env), "https://{env:GW", "not closed");
        assert_eq!(filled("https://a.example", &env), "https://a.example");
    }

    #[test]
    fn bedrock_is_its_own_hosts_never_all_of_amazon() {
        let env = [("CLAUDE_CODE_USE_BEDROCK".to_owned(), "1".to_owned())];
        let hosts = reach("claude", &env).hosts;
        assert!(
            hosts.contains(&"bedrock-runtime.<region>.amazonaws.com") && hosts.contains(&"sts.<region>.amazonaws.com")
        );
        assert!(!hosts.iter().any(|host| host.contains('*')), "{hosts:?}");
    }

    #[test]
    fn an_agent_on_one_provider_reaches_no_other() {
        let hosts = |backend: &str| reach(backend, &[]).hosts;
        assert!(hosts("claude").contains(&"api.anthropic.com") && !hosts("claude").contains(&"api.openai.com"));
        assert!(hosts("codex").contains(&"auth.openai.com") && !hosts("codex").contains(&"api.anthropic.com"));
        assert!(hosts("opencode").contains(&"api.anthropic.com") && hosts("opencode").contains(&"opencode.ai"));
    }
}
