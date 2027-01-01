//! Resolve one level of calls before dispatch, then replay the approved bytes
//! in the caller's realm and journal. The script never gets filesystem access.
use super::{executor::Request, script, store, worker};
use crate::store::{BotConfig, Store};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeMap, fmt::Write as _, path::Path};

#[derive(Serialize, Deserialize)]
pub(super) struct Child {
    id: String,
    revision: i64,
    branch: String,
    file: String,
    script: String,
}
pub(super) type Children = BTreeMap<String, Child>;

pub(super) fn branch(file: &str) -> Result<String> {
    let path = Path::new(file);
    if !path.is_absolute() {
        return Ok(String::new());
    }
    super::definitions::project::branch(path.ancestors().nth(3).context("invalid project script")?)
}

pub(super) fn fingerprint(children: &Children) -> Result<String> {
    if children.is_empty() {
        return Ok(String::new());
    }
    Ok(crate::chat::files::digest_hex(&Sha256::digest(serde_json::to_vec(children)?)))
}

pub(super) fn requests(src: &str, children: &Children) -> Result<Vec<Request>> {
    let mut all = script::requests(crate::workflows::executor::known_harness, src)?;
    for child in children.values() {
        all.extend(script::requests(crate::workflows::executor::known_harness, &child.script)?);
    }
    Ok(all)
}

pub(super) fn resolve(db: &Store, id: &str, cfg: &BotConfig, file: &str, src: &str) -> Result<Children> {
    let nested = script::children(crate::workflows::executor::known_harness, src)?;
    let mut result = Children::new();
    if nested.is_empty() {
        return Ok(result);
    }
    let project = if Path::new(file).is_absolute() {
        Some(worker::project(cfg, file)?)
    } else {
        crate::agent::workspace::default_project(cfg)
    };
    let project = project.map(dunce::canonicalize).transpose()?;
    let rows = store::list(db)?;
    let refs = rows
        .iter()
        .map(|row| {
            let key = row["id"].as_str().context("missing workflow id")?;
            Ok((key, row["title"].as_str(), worker::file(db, key)?))
        })
        .collect::<Result<Vec<_>>>()?;
    let parent = store::owner(db, id)?;
    let mut size = src.len();
    for call in nested {
        let path = call.contains('/');
        let mut local = Vec::new();
        let mut matching = Vec::new();
        for &(key, name, ref source) in &refs {
            let title = name == Some(call.as_str());
            let location = Path::new(source);
            if !location.is_absolute() {
                if !path && title {
                    local.push((key, source));
                }
                continue;
            }
            let Some(root) = project.as_deref() else { continue };
            if path && location == root.join(&call)
                || !path
                    && location.starts_with(root)
                    && location
                        .parent()
                        .is_some_and(|p| p == root.join(".claude/workflows") || p == root.join(".codync/workflows"))
                    && (title || location.file_stem().and_then(|s| s.to_str()) == Some(&call))
            {
                matching.push((key, source));
            }
        }
        if matching.is_empty() && !path {
            if let Some(root) = project.as_deref() {
                for directory in [".claude/workflows", ".codync/workflows"] {
                    let folder = crate::opened::inside(root, Path::new(directory), false);
                    match folder {
                        Ok(dir) => ensure!(!dir.try_exists(format!("{call}.js"))?, "review the project workflow first"),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            matching = local;
        }
        let [(key, source)] = matching.as_slice() else { anyhow::bail!("choose one approved workflow for this call") };
        ensure!(*key != id, "a workflow cannot call itself");
        let owner = store::owner(db, key)?;
        ensure!(
            parent.as_ref().is_none_or(|_| owner == parent) && owner.as_ref().is_none_or(|s| s == &cfg.id),
            "choose a workflow you can access"
        );
        let (summary, _) = store::load(db, key)?.context("the nested workflow is missing")?;
        ensure!(summary["enabled"] == true, "the nested workflow is paused");
        let body = summary["script"].as_str().context("missing nested workflow script")?;
        ensure!(
            script::children(crate::workflows::executor::known_harness, body)?.is_empty(),
            "only one level of nested workflows is supported"
        );
        size += body.len();
        ensure!(size <= super::limits::MAX_SCRIPT_CHARS, "nested workflows are too large");
        result.insert(
            call,
            Child {
                id: (*key).to_owned(),
                branch: branch(source)?,
                revision: summary["revision"].as_i64().context("missing revision")?,
                file: (*source).clone(),
                script: body.to_owned(),
            },
        );
    }
    Ok(result)
}

pub(super) fn wrap(parent: &str, children: &Children) -> Result<String> {
    if children.is_empty() {
        return Ok(format!("(async function () {{\n{parent}\n}})()\n"));
    }
    let mut cases = String::new();
    for (name, child) in children {
        let (_, body) = script::format::parts(&child.script)?;
        let literal = serde_json::to_string(name)?;
        writeln!(cases, "case {literal}:return (async function(args){{\n{body}\n}})(input);")?;
    }
    Ok(format!(
        r#"(async function(workflow){{
{parent}
}})(async function(target,input){{
switch(typeof target==="string"?target:target.scriptPath){{
{cases}
default:throw new Error("Unknown workflow");
}}
}})"#
    ))
}
