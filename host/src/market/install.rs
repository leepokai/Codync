//! Installing connectors: registry install options and inputs, pasted configs, listing
//! and removal.

use super::custom::custom;
use super::registry::{listing, registry_server};
use super::runtime::{self, Runtime};
use super::{Connector, add_connector, composio, connectors, oauth, unique_id, update_connectors};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The ways a registry server can run here, each with what the user must fill in.
pub(super) fn install_options(server: &Value) -> Vec<Value> {
    let mut out = vec![];
    for (i, p) in server["packages"].as_array().into_iter().flatten().enumerate() {
        let kind = p["registryType"].as_str().unwrap_or_default();
        if !matches!(kind, "npm" | "pypi" | "oci" | "nuget")
            || p["transport"]["type"].as_str().is_some_and(|t| t != "stdio")
        {
            continue;
        }
        let env = p["environmentVariables"].as_array().into_iter().flatten().map(|e| {
            json!({"name": e["name"], "description": e["description"], "secret": e["isSecret"].as_bool().unwrap_or(false),
                   "required": e["isRequired"].as_bool().unwrap_or(false), "default": e["default"]})
        });
        let args = ["runtimeArguments", "packageArguments"]
            .iter()
            .flat_map(|k| p[*k].as_array().into_iter().flatten())
            .flat_map(|a| {
                let own = argument_input(a).map(|key| {
                    json!({"name": key, "description": a["description"], "secret": a["isSecret"].as_bool().unwrap_or(false),
                           "required": a["isRequired"].as_bool().unwrap_or(false), "default": a["default"],
                           "placeholder": a["valueHint"]})
                });
                // `{name}` parts of a set value (`-e TOKEN={token}`) are the user's to fill in.
                own.into_iter().chain(variable_inputs(&a["variables"]))
            });
        let inputs: Vec<Value> = env.chain(args).collect();
        // The runtime it needs when this computer hasn't got it: the option shows as unavailable.
        let missing = package_runtime(p).filter(|r| runtime::missing(r.command()));
        out.push(json!({"id": format!("package:{i}"), "kind": kind, "label": format!("{kind} · {}", p["identifier"].as_str().unwrap_or_default()), "inputs": inputs, "missing": missing}));
    }
    for (i, r) in server["remotes"].as_array().into_iter().flatten().enumerate() {
        if !matches!(r["type"].as_str(), Some("streamable-http" | "sse")) || r["url"].as_str().is_none() {
            continue;
        }
        // `{name}` parts of the URL are the user's to fill in.
        let variables = variable_inputs(&r["variables"]);
        let headers = r["headers"].as_array().into_iter().flatten().map(|h| {
            json!({"name": h["name"], "description": h["description"], "secret": h["isSecret"].as_bool().unwrap_or(true),
                   "required": h["isRequired"].as_bool().unwrap_or(false), "placeholder": h["value"]})
        });
        let inputs: Vec<Value> = variables.chain(headers).collect();
        // interface-text-ok: every app words the option from its `kind`
        out.push(json!({"id": format!("remote:{i}"), "kind": "remote", "label": "Hosted", "inputs": inputs}));
    }
    // Some servers list a remote per region; one of each kind is enough.
    let mut kinds = std::collections::HashSet::new();
    out.retain(|o| kinds.insert(o["kind"].as_str().unwrap_or_default().to_owned()));
    // The ways that can run here first, so the one a sheet opens on works (GitHub without Docker: Hosted).
    out.sort_by_key(|o| o["missing"].is_string());
    out
}

/// The inputs a registry template's `{name}` parts ask the user for.
fn variable_inputs(variables: &Value) -> impl Iterator<Item = Value> + '_ {
    variables.as_object().into_iter().flatten().map(|(k, v)| {
        json!({"name": k, "description": v["description"], "secret": v["isSecret"].as_bool().unwrap_or(false),
               "required": v["isRequired"].as_bool().unwrap_or(false), "default": v["default"]})
    })
}

/// The input a registry argument asks the user for: a positional's hint, or a named
/// option's name. None when the registry fixes it (a set value, or a bare flag).
fn argument_input(a: &Value) -> Option<String> {
    if a["value"].is_string() {
        return None;
    }
    let text = |k: &str| a[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    match a["type"].as_str() {
        Some("named") => text("name").filter(|_| a["valueHint"].is_string() || a["default"].is_string()),
        _ => text("valueHint").or_else(|| text("name")).or_else(|| Some("value".into())),
    }
}

/// A registry argument list as command-line words, taking values from the user's inputs.
fn arguments<'a>(
    list: impl IntoIterator<Item = &'a Value>,
    input: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>> {
    let mut out = vec![];
    for a in list {
        let named = a["type"] == "named";
        let name = a["name"].as_str().unwrap_or_default();
        let value = match argument_input(a) {
            None if a["value"].is_string() => match fill_value(a, input)? {
                Some(v) => Some(v),
                None => continue,
            },
            None => None,
            Some(key) => match input(&key).or_else(|| a["default"].as_str().map(str::to_owned)) {
                Some(v) => Some(v),
                None if a["isRequired"].as_bool().unwrap_or(false) => bail!("{key} is required."),
                None => continue,
            },
        };
        if named && !name.is_empty() {
            out.push(name.to_owned());
        }
        out.extend(value);
    }
    Ok(out)
}

/// A set value with its `{name}` parts filled from the user's inputs or their defaults. None when
/// an optional part is left empty: the whole argument, flag and value, is left out.
fn fill_value(a: &Value, input: &dyn Fn(&str) -> Option<String>) -> Result<Option<String>> {
    let template = a["value"].as_str().unwrap_or_default();
    if undescribed(template, &a["variables"]) {
        return Err(InstallRefused::UNDESCRIBED_PART.into());
    }
    let mut values = BTreeMap::new();
    for (k, v) in a["variables"].as_object().into_iter().flatten() {
        match input(k).or_else(|| v["default"].as_str().map(str::to_owned)) {
            Some(x) => {
                values.insert(k.as_str(), x);
            }
            None if v["isRequired"].as_bool().unwrap_or(false) => bail!("{k} is required."),
            None => return Ok(None),
        }
    }
    Ok(Some(fill_parts(template, |k| values.get(k).cloned())))
}

/// A container's runtime arguments with each filled-in `-e NAME={…}` taken out as env, so the
/// value reaches the container as `-e NAME` and stays out of its command line.
fn container_env<'a>(
    list: &'a Value,
    input: &dyn Fn(&str) -> Option<String>,
) -> Result<(BTreeMap<String, String>, Vec<&'a Value>)> {
    let (mut env, mut rest) = (BTreeMap::new(), vec![]);
    for a in list.as_array().into_iter().flatten() {
        if matches!(a["name"].as_str(), Some("-e" | "--env")) && a["variables"].is_object() {
            let Some(filled) = fill_value(a, input)? else { continue };
            if let Some((k, v)) = filled.split_once('=') {
                env.insert(k.to_owned(), v.to_owned());
                continue;
            }
        }
        rest.push(a);
    }
    Ok((env, rest))
}

/// Whether a stored install still holds one of the package's set values with its `{name}` parts
/// unfilled, as installs from before they were filled in do.
fn unfilled(p: &Value, args: &[String]) -> bool {
    ["runtimeArguments", "packageArguments"]
        .iter()
        .flat_map(|k| p[*k].as_array().into_iter().flatten())
        .filter_map(|a| a["value"].as_str().filter(|v| has_placeholder(v)))
        .any(|v| args.iter().any(|a| a == v))
}

/// Whether a template has a `{name}` part its `variables` don't describe.
fn undescribed(template: &str, variables: &Value) -> bool {
    has_placeholder(&fill_parts(template, |k| variables.get(k).map(|_| String::new())))
}

/// A template with each `{name}` part that `value` knows filled in, in one pass: a filled-in
/// value is never read for parts again.
fn fill_parts(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let (mut out, mut rest) = (String::new(), template);
    while let Some((head, tail)) = rest.split_once('{') {
        out.push_str(head);
        if let Some((v, after)) = tail.split_once('}').and_then(|(k, after)| Some((value(k)?, after))) {
            out.push_str(&v);
            rest = after;
        } else {
            out.push('{');
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

/// Whether text still holds a `{name}` part to fill in (JSON's braces aren't one).
fn has_placeholder(text: &str) -> bool {
    text.split('{').skip(1).any(|rest| {
        rest.split_once('}')
            .is_some_and(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    })
}

/// A registry entry Codync can't run as it's written; `category` is `connector_install_failed`'s `error`.
#[derive(Debug)]
pub struct InstallRefused {
    pub category: &'static str,
    message: &'static str,
}

impl InstallRefused {
    /// An argument with a `{name}` part the registry doesn't describe (issue #711's kind of entry).
    pub const UNDESCRIBED_PART: Self = Self {
        category: "undescribed_argument",
        message: "This server's arguments have parts the registry doesn't describe. Add it as a custom connector.",
    };
}

impl std::fmt::Display for InstallRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for InstallRefused {}

/// Puts the user's values into a URL's `{name}` parts, or their defaults.
fn fill_url(url: &str, variables: &Value, input: &dyn Fn(&str) -> Option<String>) -> Result<String> {
    if undescribed(url, variables) {
        bail!("This server's URL has parts the registry doesn't describe. Add it as a custom connector.");
    }
    let mut values = BTreeMap::new();
    for (k, v) in variables.as_object().into_iter().flatten() {
        let value =
            input(k).or_else(|| v["default"].as_str().map(str::to_owned)).ok_or_else(|| anyhow!("{k} is required."))?;
        values.insert(k.as_str(), value);
    }
    Ok(fill_parts(url, |k| values.get(k).cloned()))
}

/// Fills `{placeholder}` in a header template with the user's value, or uses it as-is.
fn fill(template: Option<&str>, value: &str) -> String {
    match template {
        Some(t) if t.contains('{') && t.contains('}') => {
            let (head, rest) = t.split_once('{').unwrap_or((t, ""));
            let tail = rest.split_once('}').map_or("", |(_, tail)| tail);
            format!("{head}{value}{tail}")
        }
        _ => value.to_owned(),
    }
}

/// The exact package reference passed to the runtime. OCI embeds its version in
/// the identifier; server metadata cannot pin an otherwise floating image.
pub(super) fn package_reference(p: &Value) -> Result<String> {
    let id = p["identifier"].as_str().ok_or_else(|| anyhow!("package has no identifier"))?;
    let unpinned = || anyhow!("{id} has no pinned version in the MCP Registry, so it can't be installed safely.");
    let pinned = |v: &str| !v.is_empty() && v != "latest" && !v.contains(['^', '~', '*', ' ']);
    if p["registryType"] == "oci" {
        let valid = if let Some((_, digest)) = id.split_once('@') {
            digest
                .strip_prefix("sha256:")
                .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        } else {
            // A registry port is not an image tag.
            id.rsplit('/').next().and_then(|name| name.rsplit_once(':')).is_some_and(|(_, tag)| {
                pinned(tag)
                    && tag.len() <= 128
                    && tag.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                    && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            })
        };
        if !valid {
            return Err(unpinned());
        }
        return Ok(id.to_owned());
    }
    let version = p["version"].as_str().filter(|v| pinned(v)).ok_or_else(unpinned)?;
    Ok(if p["registryType"] == "pypi" { format!("{id}=={version}") } else { format!("{id}@{version}") })
}

/// The runtime that runs a registry package.
fn package_runtime(p: &Value) -> Option<Runtime> {
    p["registryType"].as_str().and_then(Runtime::for_package)
}

/// Installs a registry server with the user's inputs (`{NAME: value}`).
pub async fn install_connector(store: &crate::store::Store, name: &str, option: &str, inputs: &Value) -> Result<Value> {
    let server = registry_server(name).await?;
    runnable(&server, option)?;
    install_server(store, &server, name, option, inputs).await
}

/// Refuses `option` of `server` when the runtime it needs isn't on this computer.
fn runnable(server: &Value, option: &str) -> Result<()> {
    // The package itself, not the offered list: a later package of a kind already offered isn't listed.
    let Some(index) = option.strip_prefix("package:").and_then(|i| i.parse::<usize>().ok()) else { return Ok(()) };
    let needs = package_runtime(&server["packages"][index]).map(Runtime::command);
    if let Some(command) = needs.filter(|c| runtime::missing(c)) {
        bail!("This way of running it needs {command}, which isn't installed on this computer.");
    }
    Ok(())
}

/// A server that's installed already stays as it is when the call brings no values and runs it the
/// same way (Connect again after its sign-in or check failed); otherwise it's rebuilt with the new ones,
/// as is one whose arguments still hold a set value's unfilled `{name}` parts (answering `rebuilt`).
async fn install_server(
    store: &crate::store::Store,
    server: &Value,
    name: &str,
    option: &str,
    inputs: &Value,
) -> Result<Value> {
    let input = |k: &str| inputs[k].as_str().filter(|v| !v.is_empty()).map(str::to_owned);
    let (kind, index) = option.split_once(':').ok_or_else(|| anyhow!("unknown install option"))?;
    let index: usize = index.parse()?;
    let all = connectors(store)?;
    let typed = inputs.as_object().is_some_and(|m| m.values().any(|v| v.as_str().is_some_and(|s| !s.is_empty())));
    let command =
        if kind == "package" { package_runtime(&server["packages"][index]).map(Runtime::command) } else { None };
    let existing = all.iter().find(|c| c.registry_name.as_deref() == Some(name) && c.command.as_deref() == command);
    let rebuilt = kind == "package" && existing.is_some_and(|c| unfilled(&server["packages"][index], &c.args));
    if let Some(c) = existing
        && !typed
        && !rebuilt
    {
        return Ok(c.public());
    }
    let title =
        listing(server, &all).and_then(|l| l["title"].as_str().map(str::to_owned)).unwrap_or_else(|| name.into());
    let mut c = Connector {
        id: unique_id(&title, &all.iter().map(|c| c.id.clone()).collect::<Vec<_>>()),
        name: title,
        description: server["description"].as_str().unwrap_or_default().to_owned(),
        registry_name: Some(name.to_owned()),
        command: None,
        args: vec![],
        env: BTreeMap::new(),
        url: None,
        headers: BTreeMap::new(),
        tool_timeout_sec: None,
        oauth: None,
        auth_revision: String::new(),
    };
    match kind {
        "package" => {
            let p = server["packages"].get(index).ok_or_else(|| anyhow!("unknown package"))?;
            let reference = package_reference(p)?;
            for e in p["environmentVariables"].as_array().into_iter().flatten() {
                let Some(k) = e["name"].as_str() else { continue };
                match input(k).or_else(|| e["default"].as_str().map(str::to_owned)) {
                    Some(v) => {
                        c.env.insert(k.to_owned(), v);
                    }
                    None if e["isRequired"].as_bool().unwrap_or(false) => bail!("{k} is required."),
                    None => {}
                }
            }
            let runtime = if command == Some("docker") {
                let (env, rest) = container_env(&p["runtimeArguments"], &input)?;
                c.env.extend(env);
                arguments(rest, &input)?
            } else {
                arguments(p["runtimeArguments"].as_array().into_iter().flatten(), &input)?
            };
            let package = arguments(p["packageArguments"].as_array().into_iter().flatten(), &input)?;
            let command = command.ok_or_else(|| anyhow!("This package type isn't supported."))?;
            let mut args = match command {
                "npx" => vec!["-y".to_owned()],
                "docker" => {
                    let mut args = vec!["run".to_owned(), "-i".into(), "--rm".into()];
                    for k in c.env.keys() {
                        args.extend(["-e".into(), k.clone()]);
                    }
                    args
                }
                _ => vec![],
            };
            // Runtime arguments come before the package; skip the fixed flags we already pass
            // (`-e`, `-p` and other repeatable ones stay: each brings its own value).
            for a in runtime {
                if !(matches!(a.as_str(), "-y" | "-i" | "--rm") && args.contains(&a)) {
                    args.push(a);
                }
            }
            args.push(reference);
            if p["registryType"] == "nuget" {
                args.push("--yes".into());
            }
            args.extend(package);
            c.command = Some(command.into());
            c.args = args;
        }
        "remote" => {
            let r = server["remotes"].get(index).ok_or_else(|| anyhow!("unknown remote"))?;
            c.url = Some(fill_url(r["url"].as_str().unwrap_or_default(), &r["variables"], &input)?);
            for h in r["headers"].as_array().into_iter().flatten() {
                let Some(k) = h["name"].as_str() else { continue };
                match input(k) {
                    Some(v) => {
                        c.headers.insert(k.to_owned(), fill(h["value"].as_str(), &v));
                    }
                    None if h["isRequired"].as_bool().unwrap_or(false) => bail!("{k} is required."),
                    None => {}
                }
            }
        }
        _ => bail!("unknown install option"),
    }
    if let Some(url) = &c.url
        && oauth::required(url, &c.headers).await
    {
        c.oauth = Some(oauth::OAuth::default());
    }
    let mut out = add_connector(store, c)?;
    if rebuilt {
        out["rebuilt"] = true.into();
    }
    Ok(out)
}

/// Adds every server in a pasted MCP config: the `mcpServers` / `servers` JSON that
/// Claude, Cursor, VS Code and most READMEs use, or one server's own entry.
pub async fn import_connectors(store: &crate::store::Store, config: &str) -> Result<Value> {
    let v: Value = serde_json::from_str(config.trim()).map_err(|e| anyhow!("That isn't valid JSON: {e}"))?;
    let servers = config_servers(&v);
    if servers.is_empty() {
        bail!("There are no MCP servers in that config.");
    }
    let all = connectors(store)?;
    let mut pending = vec![];
    for (name, entry) in servers {
        pending.push(custom(&name, &entry, &all).await.with_context(|| name.clone())?);
    }
    update_connectors(store, |all| {
        let mut added = vec![];
        for mut c in pending {
            c.id = unique_id(&c.name, &all.iter().map(|c| c.id.clone()).collect::<Vec<_>>());
            added.push(c.public());
            all.push(c);
        }
        Ok(json!({"items":added}))
    })
}

/// The named server entries in a pasted config.
fn config_servers(v: &Value) -> Vec<(String, Value)> {
    match ["mcpServers", "servers", "context_servers"].iter().find_map(|k| v[*k].as_object()) {
        Some(map) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        None if v["command"].is_string() || v["url"].is_string() => {
            vec![(v["name"].as_str().unwrap_or("Custom").to_owned(), v.clone())]
        }
        // `{"github": {"command": …}}`: the map without its wrapper.
        None => v
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, e)| e.is_object())
            .map(|(k, e)| (k.clone(), e.clone()))
            .collect(),
    }
}

/// Installed MCP servers, then the apps connected through Composio.
pub fn list_connectors(store: &crate::store::Store) -> Result<Value> {
    let mut items: Vec<Value> = connectors(store)?
        .iter()
        .map(|c| {
            let mut public = c.public();
            super::health::annotate(store, c, &mut public);
            public
        })
        .collect();
    items.extend(composio::connections(store)?.iter().filter(|c| c.active()).map(|c| {
        json!({
            "id": format!("{}{}", composio::PREFIX, c.toolkit),
            "name": c.name,
            "description": format!("{} through Composio", c.name),
            "registryName": null,
            "kind": "composio",
            "command": null,
            "url": null,
            "keys": [],
            "needsReconnect": false,
            "logo": c.logo,
        })
    }));
    Ok(json!({"items": items}))
}

/// Removes connector `id`, and gives back the registry's name of it, when it came from there.
pub fn remove_connector(store: &crate::store::Store, id: &str) -> Result<Option<String>> {
    let registry = update_connectors(store, |all| {
        let registry = all.iter().find(|c| c.id == id).and_then(|c| c.registry_name.clone());
        all.retain(|c| c.id != id);
        Ok(registry)
    })?;
    super::health::clear(store, id);
    Ok(registry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn installing_again_with_new_values_rebuilds_the_connector_in_place() {
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("store");
        let package = |kind: &str| {
            json!({"registryType": kind, "identifier": "server", "version": "1.0.0",
                   "environmentVariables": [{"name": "API_KEY", "isRequired": kind == "npm"}]})
        };
        let name = "io.example/server";
        let server = json!({"name": name, "packages": [package("npm"), package("pypi")]});
        let only = || connectors(&store).expect("read").pop().expect("one connector");
        let first =
            install_server(&store, &server, name, "package:0", &json!({"API_KEY": "wrong"})).await.expect("add");
        assert_eq!(first.get("toolTimeoutSec"), Some(&Value::Null));
        update_connectors(&store, |all| {
            all[0].tool_timeout_sec = Some(600);
            Ok(())
        })
        .unwrap();
        install_server(&store, &server, name, "package:0", &json!({"API_KEY": "right"})).await.expect("new key");
        // Connect again with nothing typed keeps it (and its sign-in) as it is.
        install_server(&store, &server, name, "package:0", &json!({"API_KEY": ""})).await.expect("retry");
        assert_eq!(
            (only().id, only().env["API_KEY"].clone()),
            (first["id"].as_str().expect("id").to_owned(), "right".into())
        );
        assert_eq!(only().tool_timeout_sec, Some(600));
        install_server(&store, &server, name, "package:1", &json!({})).await.expect("another runtime");
        assert_eq!(only().command.as_deref(), Some("uvx"));
        assert_eq!(only().id, first["id"].as_str().unwrap());
        assert_eq!(only().tool_timeout_sec, Some(600));
        assert_eq!(connectors(&store).expect("read").len(), 1);
    }

    #[test]
    fn a_prepared_replacement_inherits_the_timeout_saved_before_it_takes_the_lock() {
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let prepared: Connector = serde_json::from_value(json!({
            "id":"old", "name":"Server", "registryName":"io.example/server", "command":"uvx", "toolTimeoutSec":600,
        }))
        .unwrap();
        let saved: Connector = serde_json::from_value(json!({
            "id":"saved", "name":"Server", "registryName":"io.example/server", "command":"npx", "toolTimeoutSec":900,
        }))
        .unwrap();
        super::super::save_connectors(&store, &[saved]).unwrap();
        let replaced = add_connector(&store, prepared).unwrap();
        assert_eq!(replaced["id"], "saved");
        assert_eq!(replaced["command"], "uvx");
        assert_eq!(replaced["toolTimeoutSec"], 900);
        assert_eq!(connectors(&store).unwrap()[0].tool_timeout_sec, Some(900));
    }

    #[test]
    fn a_way_to_run_whose_runtime_is_missing_says_so_and_goes_last() {
        let server = json!({"name": "io.github.github/github-mcp-server",
            "packages": [{"registryType": "oci", "identifier": "ghcr.io/github/github-mcp-server:2.3.0", "transport": {"type": "stdio"}}],
            "remotes": [{"type": "streamable-http", "url": "https://api.githubcopilot.com/mcp/"}]});
        let empty = std::env::temp_dir().join(format!("codync-no-runtimes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&empty).unwrap();
        let options = {
            let _path = codync_agent::backends::TestSearchPath::set(empty.clone());
            install_options(&server)
        };
        assert_eq!(options[0]["kind"], "remote", "the sheet opens on Hosted");
        assert!(options[0]["missing"].is_null());
        assert_eq!(options[1]["kind"], "oci");
        assert_eq!(options[1]["missing"], "docker");
        let refused = {
            let _path = codync_agent::backends::TestSearchPath::set(empty.clone());
            runnable(&server, "package:0").expect_err("docker isn't here")
        };
        assert!(refused.to_string().contains("needs docker"), "{refused}");
        runnable(&server, "remote:0").expect("hosted runs anywhere");
        // A second package of a kind already offered isn't listed, and is refused all the same.
        let mut two = server.clone();
        let first = two["packages"][0].clone();
        two["packages"].as_array_mut().expect("packages").push(first);
        let hidden = {
            let _path = codync_agent::backends::TestSearchPath::set(empty.clone());
            runnable(&two, "package:1")
        };
        assert!(hidden.is_err(), "an unlisted package needs its runtime too");
        std::fs::remove_dir_all(&empty).unwrap();
    }

    #[tokio::test]
    async fn issue_711_github_oci_entry_runs_its_image() {
        // The MCP Registry's io.github.github/github-mcp-server 2.3.0 OCI package.
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("store");
        let name = "io.github.github/github-mcp-server";
        let server = json!({"name": name, "packages": [{
            "registryType": "oci", "identifier": "ghcr.io/github/github-mcp-server:2.3.0", "transport": {"type": "stdio"},
            "runtimeArguments": [
                {"type": "named", "name": "-p", "value": "127.0.0.1:8085:8085"},
                {"type": "named", "name": "-e", "value": "GITHUB_OAUTH_CALLBACK_PORT=8085"},
                {"type": "named", "name": "-e", "value": "GITHUB_PERSONAL_ACCESS_TOKEN={token}",
                 "variables": {"token": {"format": "string", "isSecret": true}}},
            ],
        }]});
        let without_token = [
            "run",
            "-i",
            "--rm",
            "-p",
            "127.0.0.1:8085:8085",
            "-e",
            "GITHUB_OAUTH_CALLBACK_PORT=8085",
            "ghcr.io/github/github-mcp-server:2.3.0",
        ];
        install_server(&store, &server, name, "package:0", &json!({})).await.expect("add");
        let c = connectors(&store).expect("read").pop().expect("one connector");
        assert_eq!(c.args, without_token);
        let options = install_options(&server);
        assert_eq!(
            options[0]["inputs"],
            json!([{"name": "token", "description": null, "secret": true, "required": false, "default": null}])
        );
        // A token reaches the container from the env, never in its command line.
        install_server(&store, &server, name, "package:0", &json!({"token": "ghp_secret"})).await.expect("token");
        let c = connectors(&store).expect("read").pop().expect("one connector");
        assert_eq!(c.env["GITHUB_PERSONAL_ACCESS_TOKEN"], "ghp_secret");
        assert_eq!(
            c.args,
            [
                "run",
                "-i",
                "--rm",
                "-e",
                "GITHUB_PERSONAL_ACCESS_TOKEN",
                "-p",
                "127.0.0.1:8085:8085",
                "-e",
                "GITHUB_OAUTH_CALLBACK_PORT=8085",
                "ghcr.io/github/github-mcp-server:2.3.0"
            ]
        );
        // Connect again with nothing typed keeps it as it is.
        let again = install_server(&store, &server, name, "package:0", &json!({})).await.expect("again");
        assert_eq!(again["rebuilt"], Value::Null);
        // One installed before the fix, with the placeholder in its command line, is rebuilt by Connect again.
        update_connectors(&store, |all| {
            all[0].args.insert(3, "GITHUB_PERSONAL_ACCESS_TOKEN={token}".into());
            Ok(())
        })
        .expect("break it");
        let answer = install_server(&store, &server, name, "package:0", &json!({})).await.expect("rebuild");
        assert_eq!(answer["rebuilt"], true);
        let fixed = connectors(&store).expect("read").pop().expect("one connector");
        assert_eq!(
            (fixed.id.as_str(), fixed.args.as_slice()),
            (c.id.as_str(), without_token.map(String::from).as_slice())
        );
        // A user's own value with braces in it is not a template left unfilled.
        assert!(!unfilled(&server["packages"][0], &["issue-{id}".to_owned(), "${HOME}/x".to_owned()]));
    }

    #[test]
    fn set_values_fill_their_parts_or_are_left_out() {
        let list = json!([
            {"type": "named", "name": "--key", "value": "k={key}", "variables": {"key": {}}},
            {"type": "named", "name": "--region", "value": "{region}", "variables": {"region": {"default": "us"}}},
            {"type": "positional", "value": "{\"a\": 1}"},
        ]);
        let none = |_: &str| None;
        assert_eq!(arguments(list.as_array().unwrap(), &none).unwrap(), ["--region", "us", "{\"a\": 1}"]);
        let key = |k: &str| (k == "key").then(|| "v".to_owned());
        assert_eq!(
            arguments(list.as_array().unwrap(), &key).unwrap(),
            ["--key", "k=v", "--region", "us", "{\"a\": 1}"]
        );
        let required =
            json!([{"type": "named", "name": "-t", "value": "{t}", "variables": {"t": {"isRequired": true}}}]);
        assert!(arguments(required.as_array().unwrap(), &none).is_err());
        let undescribed = json!([{"type": "named", "name": "-t", "value": "{t}"}]);
        let error = arguments(undescribed.as_array().unwrap(), &none).unwrap_err();
        assert_eq!(error.downcast_ref::<InstallRefused>().expect("categorized").category, "undescribed_argument");
        // A filled-in value is never read for parts again.
        let two = json!([{"type": "positional", "value": "{a}:{b}", "variables": {"a": {}, "b": {}}}]);
        let input = |k: &str| Some(if k == "a" { "x{b}" } else { "SECRET" }.to_owned());
        assert_eq!(arguments(two.as_array().unwrap(), &input).unwrap(), ["x{b}:SECRET"]);
    }

    #[test]
    fn oci_references_do_not_need_a_separate_package_version() {
        for id in [
            "ghcr.io/github/github-mcp-server:2.0.2".to_owned(),
            "localhost:5000/team/server:2.0.2".to_owned(),
            "server:v2.0.2-rc.1".to_owned(),
            format!("ghcr.io/team/server@sha256:{}", "a".repeat(64)),
            format!("ghcr.io/team/server:latest@sha256:{}", "b".repeat(64)),
        ] {
            let mut package = json!({"registryType": "oci", "identifier": id});
            assert_eq!(package_reference(&package).unwrap(), id);
            // Older registry entries also supply a separate package version.
            package["version"] = json!("0.20.0");
            assert_eq!(package_reference(&package).unwrap(), id);
        }
    }

    #[test]
    fn package_metadata_cannot_pin_a_floating_or_invalid_oci_reference() {
        for id in [
            "ghcr.io/github/github-mcp-server",
            "localhost:5000/team/server",
            "server:latest",
            "server:",
            "server:^2.0.2",
            "server:2.*",
            "server:2.0.2 invalid",
            "server:2.0.2\n",
            "server@sha256:",
            "server@sha256:not-a-digest",
            "server:2.0.2@sha256:invalid",
        ] {
            for version in [Value::Null, json!("2.0.2")] {
                let package = json!({"registryType": "oci", "identifier": id, "version": version});
                assert!(package_reference(&package).is_err(), "accepted {package}");
            }
        }
    }

    #[test]
    fn other_registries_still_require_their_own_package_version() {
        for (kind, expected) in [("npm", "server@2.0.2"), ("pypi", "server==2.0.2"), ("nuget", "server@2.0.2")] {
            let mut package = json!({"registryType": kind, "identifier": "server", "version": "2.0.2"});
            assert_eq!(package_reference(&package).unwrap(), expected);
            for version in [Value::Null, json!(""), json!("latest"), json!("^2.0.2"), json!("~2.0.2"), json!("*")] {
                package["version"] = version;
                assert!(package_reference(&package).is_err(), "accepted {package}");
            }
        }
    }

    #[test]
    fn registry_arguments_become_words() {
        let list = json!([
            {"type": "named", "name": "--rm"},
            {"type": "named", "name": "--db", "valueHint": "path", "isRequired": true},
            {"type": "named", "name": "--mode", "value": "ro"},
            {"type": "positional", "valueHint": "source", "isRequired": false},
        ]);
        let input = |k: &str| (k == "--db").then(|| "/tmp/a.db".to_owned());
        assert_eq!(arguments(list.as_array().unwrap(), &input).unwrap(), ["--rm", "--db", "/tmp/a.db", "--mode", "ro"]);
        assert!(arguments(list.as_array().unwrap(), &|_: &str| None).is_err(), "--db is required");
        assert_eq!(argument_input(&list[0]), None);
        assert_eq!(argument_input(&list[3]).as_deref(), Some("source"));
    }

    #[test]
    fn url_templates_fill_in() {
        let vars = json!({"agent_id": {"isRequired": true}, "region": {"default": "us"}});
        let input = |k: &str| (k == "agent_id").then(|| "a1".to_owned());
        assert_eq!(fill_url("https://x/{region}/{agent_id}/mcp", &vars, &input).unwrap(), "https://x/us/a1/mcp");
        assert!(fill_url("https://x/{agent_id}", &vars, &|_: &str| None).is_err());
        assert!(fill_url("https://x/{other}", &json!({}), &|_: &str| None).is_err());
    }

    #[test]
    fn pasted_configs_list_their_servers() {
        let claude = json!({"mcpServers": {"github": {"command": "npx", "args": ["-y", "x"]}, "linear": {"url": "https://l/mcp"}}});
        assert_eq!(config_servers(&claude).len(), 2);
        let vscode = json!({"servers": {"a": {"type": "sse", "url": "https://a/sse"}}});
        assert_eq!(config_servers(&vscode)[0].0, "a");
        let one = json!({"command": "uvx", "args": ["y"]});
        assert_eq!(config_servers(&one)[0].0, "Custom");
        let bare = json!({"fs": {"command": "npx"}});
        assert_eq!(config_servers(&bare)[0].0, "fs");
    }

    #[test]
    fn header_templates_are_filled() {
        assert_eq!(fill(Some("Bearer {api_key}"), "abc"), "Bearer abc");
        assert_eq!(fill(Some("token"), "abc"), "abc");
        assert_eq!(fill(None, "abc"), "abc");
    }
}
