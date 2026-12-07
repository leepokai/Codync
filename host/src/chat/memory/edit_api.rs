//! The user's own edits on the apps' memory screen: a line of `MEMORY.md` (add, change, take out, move into a note),
//! and a note as a whole (save, rename, delete, bring back a version). The user may change anything; what they take
//! out is forgotten (`codync_mem::files::settle`), so no bot or dreaming writes it back. Each write is
//! compare-and-swap on the hash the app read: when the file changed meanwhile (a bot, dreaming, another device),
//! nothing is written and the app gets the file as it is now to redo the edit on.

use super::files::{self, Conflict, Writer};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};
use codync_mem::check::Refusal;
use codync_mem::files::{self as mf, Author, Cause, MAIN};
use serde_json::{Value, json};

/// The edit methods, each answering `{saved, file, hash, warnings}`, or `{conflict: {file, content, hash}}` when the
/// file changed since the app read it. A refused edit is an error saying why.
pub fn call(hub: &Hub, cfg: &BotConfig, method: &str, b: &Value) -> Result<Value> {
    let op = Op::of(method, b)?;
    let layer = (b["shared"] != true).then_some(cfg.id.as_str());
    let edit = Edit { hub, layer };
    let result = match op {
        Op::LineAdd | Op::LineEdit | Op::LineDelete | Op::LineMove => edit.line(b),
        Op::FileCreate | Op::MainSave | Op::FileSave => edit.save(b),
        Op::FileRename => edit.rename(b),
        Op::FileDelete => edit.delete(b),
        Op::FileRestore => edit.restore(b),
    };
    report(hub, op, layer.is_none(), &result);
    match result {
        Err(error) => match error.downcast_ref::<Conflict>() {
            Some(changed) => conflict(&changed.name, layer),
            None => Err(error),
        },
        ok => ok,
    }
}

/// What an edit does, as `memory_edited` names it.
#[derive(Clone, Copy)]
enum Op {
    LineAdd,
    LineEdit,
    LineDelete,
    LineMove,
    FileCreate,
    MainSave,
    FileSave,
    FileRename,
    FileDelete,
    FileRestore,
}

impl Op {
    fn of(method: &str, b: &Value) -> Result<Self> {
        Ok(match method {
            "editMemoryLine" => match (line_args(b), b["to"].is_string()) {
                ((None, None), _) => bail!("old or new required"),
                ((Some(_), _), true) => Self::LineMove,
                ((None, Some(_)), _) => Self::LineAdd,
                ((Some(_), Some(_)), false) => Self::LineEdit,
                ((Some(_), None), false) => Self::LineDelete,
            },
            "saveMemoryFile" if b["base"].is_null() => Self::FileCreate,
            "saveMemoryFile" if b["file"] == MAIN => Self::MainSave,
            "saveMemoryFile" => Self::FileSave,
            "renameMemoryFile" => Self::FileRename,
            "deleteMemoryFile" => Self::FileDelete,
            "restoreMemoryFile" => Self::FileRestore,
            _ => bail!("unknown method: {method}"),
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::LineAdd => "line_add",
            Self::LineEdit => "line_edit",
            Self::LineDelete => "line_delete",
            Self::LineMove => "line_move",
            Self::FileCreate => "file_create",
            Self::MainSave => "main_save",
            Self::FileSave => "file_save",
            Self::FileRename => "file_rename",
            Self::FileDelete => "file_delete",
            Self::FileRestore => "file_restore",
        }
    }
}

/// `editMemoryLine`'s `old` and `new`, a blank `new` as none.
fn line_args(b: &Value) -> (Option<&str>, Option<&str>) {
    (b["old"].as_str(), b["new"].as_str().map(str::trim).filter(|n| !n.is_empty()))
}

struct Edit<'a> {
    hub: &'a Hub,
    layer: Option<&'a str>,
}

impl Edit<'_> {
    /// `{old?, new?, base?, to?}`: `new` alone adds a line, `old` and `new` change it, `old` alone takes it out
    /// (forgets it), or with `to` moves it word for word to the end of that note (made when there is none).
    fn line(&self, b: &Value) -> Result<Value> {
        let (old, new) = line_args(b);
        let before = files::read(self.layer, MAIN)?;
        let content = before.as_deref().unwrap_or_default();
        let after = mf::edit_line(content, old, new).ok_or_else(|| Conflict { name: MAIN.into() })?;
        if let (Some(old), Some(to)) = (old, b["to"].as_str()) {
            self.move_to(old, to)?;
        }
        self.write(MAIN, Some(&after), before.as_deref(), Cause::Edit)
    }

    /// Appends `fact` to note `to`, as its own line; a new note takes the fact as its description too. A note that
    /// already holds it (a retry after `MEMORY.md` changed meanwhile) stays as it is.
    fn move_to(&self, fact: &str, to: &str) -> Result<()> {
        if to == MAIN {
            bail!("pick a note to move the line to");
        }
        let before = files::read(self.layer, to)?;
        let after = match before.as_deref() {
            Some(content) if mf::edit_line(content, Some(fact), None).is_some() => return Ok(()),
            Some(content) => format!("{}\n- {fact}\n", content.trim_end()),
            None => mf::compose_note(fact, &format!("- {fact}")),
        };
        self.write(to, Some(&after), before.as_deref(), Cause::Edit).map(drop)
    }

    /// `{file, base, content}` for `MEMORY.md` or a note as it is, or `{file, base, description, body}` for a note:
    /// `base` is the hash the app read (`null`: a new file).
    fn save(&self, b: &Value) -> Result<Value> {
        let name = str_arg(b, "file")?;
        let after = match (b["content"].as_str(), b["description"].as_str()) {
            (Some(content), _) => content.to_owned(),
            (None, Some(description)) if name != MAIN => {
                mf::compose_note(description, b["body"].as_str().unwrap_or_default())
            }
            _ => bail!("content, or a note's description and body, required"),
        };
        let base = b["base"].as_str();
        if base.is_none() && files::read(self.layer, name)?.is_some() {
            bail!("There is already a note named {name}.");
        }
        self.write_over(name, Some(&after), base, Cause::Edit)
    }

    /// `{file, to, base}`: the note under its new name, the old name gone. The facts it holds aren't forgotten,
    /// since they are still in the layer.
    fn rename(&self, b: &Value) -> Result<Value> {
        let (name, to) = (str_arg(b, "file")?, str_arg(b, "to")?);
        if name == MAIN || to == MAIN || !mf::valid_name(to) {
            bail!("{NAME_RULE}");
        }
        if files::read(self.layer, to)?.is_some() {
            bail!("There is already a note named {to}.");
        }
        let content = files::read(self.layer, name)?.ok_or_else(|| anyhow!("There's no {name}."))?;
        if b["base"].as_str() != Some(mf::hash(&content).as_str()) {
            return Err(Conflict { name: name.into() }.into());
        }
        // The content is the user's already: only the name is new, so it isn't checked again.
        self.put(to, Some(&content), None, Cause::Edit, &[])?;
        let gone = self.write(name, None, Some(&content), Cause::Delete)?;
        Ok(json!({"saved": true, "file": to, "hash": mf::hash(&content), "warnings": gone["warnings"]}))
    }

    /// `{file, base}`: the note deleted, and what it held forgotten. `MEMORY.md` stays: its lines go one by one.
    fn delete(&self, b: &Value) -> Result<Value> {
        let name = str_arg(b, "file")?;
        if name == MAIN {
            bail!("MEMORY.md stays; take its lines out instead.");
        }
        self.write_over(name, None, b["base"].as_str(), Cause::Delete)
    }

    /// `{file, version}`: that earlier version of the file brought back over what it is now.
    fn restore(&self, b: &Value) -> Result<Value> {
        let name = str_arg(b, "file")?;
        let id = b["version"].as_i64().ok_or_else(|| anyhow!("version required"))?;
        let version = self.hub.store.memory_read(|c| mf::version(c, id))?;
        let version = version
            .filter(|v| v.name == name && v.bot.as_deref() == self.layer)
            .ok_or_else(|| anyhow!("There's no such version of {name}."))?;
        let now = files::read(self.layer, name)?;
        self.write(name, version.content.as_deref(), now.as_deref(), Cause::Restore)
    }

    /// Writes over the file whose hash is `base` (`None`: no file yet).
    fn write_over(&self, name: &str, after: Option<&str>, base: Option<&str>, cause: Cause) -> Result<Value> {
        let now = files::read(self.layer, name)?;
        if now.as_deref().map(mf::hash).as_deref() != base {
            return Err(Conflict { name: name.into() }.into());
        }
        self.write(name, after, now.as_deref(), cause)
    }

    /// Checks and writes the user's change over `before`, the content it was made on.
    fn write(&self, name: &str, after: Option<&str>, before: Option<&str>, cause: Cause) -> Result<Value> {
        let warnings = match after {
            Some(after) => mf::check_users(name, self.layer, before, after)?,
            None => Vec::new(),
        };
        self.put(name, after, before, cause, &warnings)
    }

    /// Writes the user's change over `before`, saying the checks' `warnings`.
    fn put(
        &self,
        name: &str,
        after: Option<&str>,
        before: Option<&str>,
        cause: Cause,
        warnings: &[Refusal],
    ) -> Result<Value> {
        let writer = Writer { author: Author::App, bot: None, cause, message: None, session: None };
        files::write(self.hub, self.layer, name, after, before.map(mf::hash).as_deref(), writer)?;
        let warnings: Vec<&str> = warnings.iter().map(|w| w.code()).collect();
        Ok(json!({"saved": true, "file": name, "hash": after.map(mf::hash), "warnings": warnings}))
    }
}

const NAME_RULE: &str = "A note's name is lowercase letters, digits and dashes, ending in .md, in up to 3 topic \
     folders (like health/allergies.md).";

/// The file as it is now, for the app to redo its edit on.
fn conflict(name: &str, layer: Option<&str>) -> Result<Value> {
    let content = files::read(layer, name)?;
    Ok(json!({"conflict": {"file": name, "content": content, "hash": content.as_deref().map(mf::hash)}}))
}

/// `memory_edited`: what the user did and how it went, never the text.
fn report(hub: &Hub, op: Op, shared: bool, result: &Result<Value>) {
    let mut p = json!({"op": op.name(), "layer": if shared { "shared" } else { "bot" }});
    match result {
        Ok(saved) => {
            p["outcome"] = "ok".into();
            p["warnings"] = saved["warnings"].clone();
        }
        Err(error) if error.downcast_ref::<Conflict>().is_some() => p["outcome"] = "conflict".into(),
        Err(error) => {
            let refused = error.downcast_ref::<Refusal>().is_some();
            p["outcome"] = if refused { "refused" } else { "failed" }.into();
            p["reason"] = crate::analytics::memory_refusal(error).into();
        }
    }
    crate::analytics::memory_edited(hub, &p);
}

fn str_arg<'a>(b: &'a Value, k: &str) -> Result<&'a str> {
    b[k].as_str().ok_or_else(|| anyhow!("{k} required"))
}
