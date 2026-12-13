//! `codync-host import`: bots from another app's export file; `codync-host export`: this computer's bots to one
//! (see `import`).

use crate::local_api::local_call_for;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

#[derive(clap::Args)]
pub struct ImportArgs {
    /// The export file (.zip).
    #[arg(required_unless_present = "skill")]
    file: Option<PathBuf>,
    /// Only list what the file holds.
    #[arg(long)]
    dry_run: bool,
    /// Import only these agents (their keys, as `--dry-run` lists them), comma-separated.
    #[arg(long, value_delimiter = ',')]
    only: Option<Vec<String>>,
    /// Print the skill that writes an export file in Grok Bot, and nothing else.
    #[arg(long)]
    skill: bool,
    /// The bots of the host a cloud computer ran before Codync added it (its setup runs this): waits for this host to
    /// start, and reports how the move went, a file that was never written too (its export failed).
    #[arg(long, hide = true)]
    moved: bool,
    #[arg(long, default_value_t = crate::service::DEFAULT_PORT)]
    port: u16,
}

pub async fn run(args: ImportArgs) -> Result<()> {
    if args.skill {
        print!("{}", crate::import::EXPORT_SKILL);
        return Ok(());
    }
    let file = args.file.context("name the export file")?;
    if args.moved {
        return moved(&file, args.port).await;
    }
    let path = std::fs::canonicalize(&file).with_context(|| format!("there's no file at {}", file.display()))?;
    let path = path.to_string_lossy();
    let timeout = Duration::from_mins(10);
    if args.dry_run {
        let v = local_call_for(args.port, "previewImport", json!({"path": path}), timeout).await?;
        print_plan(&v["plan"], &v["skipped"]);
        return Ok(());
    }
    let body = json!({"path": path, "bots": args.only});
    let v = local_call_for(args.port, "importBots", body, timeout).await?;
    for bot in list(&v["bots"]) {
        let n = |k: &str| bot[k].as_u64().unwrap_or(0);
        println!(
            "Imported {}: {} skills, {} routines, {} memories, {} files",
            text(bot, "name"),
            n("skills"),
            n("routines"),
            n("memories"),
            n("files")
        );
    }
    for group in list(&v["groups"]) {
        println!("Imported the group {}", text(group, "name"));
    }
    warnings(&v["warnings"]);
    Ok(())
}

/// `--moved`: imports `file` once this host answers (its service was just installed), reports the outcome, and deletes
/// the file once it's in. A failed import keeps it, and the old host's data folder was never touched. A partial one
/// (some bots or group chats failed) keeps it too and still succeeds: what did move runs here, so the old host must not
/// start again beside it. One where no bot came over fails like a failed import, so the old host starts again.
async fn moved(file: &std::path::Path, port: u16) -> Result<()> {
    use crate::analytics::reported::{App, CloudMoveOutcome, Reported, Track};
    let report = async |outcome| {
        let body = Track::body(App::Cli, Reported::CloudBotsMoved { outcome });
        if let Err(e) = local_call_for(port, "track", body, Duration::from_secs(5)).await {
            tracing::debug!(error = format!("{e:#}"), "the move wasn't counted");
        }
    };
    // The service was just installed: it may take a few seconds to answer, the report of a failed export too. The
    // import itself runs once.
    for _ in 0..30 {
        if local_call_for(port, "cloudStatus", json!({}), Duration::from_secs(5)).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    if !file.exists() {
        report(CloudMoveOutcome::ExportFailed).await;
        anyhow::bail!("the earlier host's bots weren't exported: its data folder is where it was");
    }
    let body = json!({"path": file.to_string_lossy()});
    let v = match local_call_for(port, "importBots", body, Duration::from_mins(10)).await {
        Ok(v) => v,
        Err(e) => {
            report(CloudMoveOutcome::ImportFailed).await;
            return Err(e.context("couldn't move the earlier host's bots"));
        }
    };
    match move_result(&v) {
        Move::Moved => {
            report(CloudMoveOutcome::Moved).await;
            std::fs::remove_file(file).with_context(|| format!("couldn't delete {}", file.display()))
        }
        Move::Partial(failed) => {
            report(CloudMoveOutcome::Partial).await;
            warnings(&v["warnings"]);
            println!("Moved all but {}: the export stays at {}", failed.join(", "), file.display());
            Ok(())
        }
        Move::NothingMoved => {
            report(CloudMoveOutcome::ImportFailed).await;
            warnings(&v["warnings"]);
            anyhow::bail!("none of the earlier host's bots moved: the export stays at {}", file.display())
        }
    }
}

/// How an `importBots` answer went for `--moved`.
#[derive(Debug, PartialEq)]
enum Move<'a> {
    Moved,
    /// Some bots or group chats didn't import (by name), at least one bot did.
    Partial(Vec<&'a str>),
    NothingMoved,
}

fn move_result(v: &Value) -> Move<'_> {
    let failed: Vec<&str> = list(&v["failed"]).iter().filter_map(Value::as_str).collect();
    if list(&v["bots"]).is_empty() {
        Move::NothingMoved
    } else if failed.is_empty() {
        Move::Moved
    } else {
        Move::Partial(failed)
    }
}

#[derive(clap::Args)]
pub struct ExportArgs {
    /// The file to write (.zip).
    file: PathBuf,
    #[arg(long, default_value_t = crate::service::DEFAULT_PORT)]
    port: u16,
}

pub async fn export(args: ExportArgs) -> Result<()> {
    let path = std::path::absolute(&args.file)?;
    let body = json!({"path": path.to_string_lossy()});
    let v = local_call_for(args.port, "exportBots", body, Duration::from_mins(10)).await?;
    println!("Exported {} bots and {} group chats to {}", v["bots"], v["groups"], path.display());
    warnings(&v["warnings"]);
    Ok(())
}

fn print_plan(plan: &Value, skipped: &Value) {
    println!("From {}:", plan["source"].as_str().filter(|s| !s.is_empty()).unwrap_or("an export"));
    for bot in list(&plan["bots"]) {
        let n = |k: &str| bot[k].as_array().map_or(0, Vec::len);
        println!(
            "  {:<24} {}  ({} skills, {} routines, {} memories{})",
            text(bot, "key"),
            text(bot, "name"),
            n("skills"),
            n("routines"),
            n("memories"),
            if bot["files"].is_string() { ", files" } else { "" }
        );
    }
    for group in list(&plan["groups"]) {
        println!("  group {:<18} {}", text(group, "key"), text(group, "name"));
    }
    for path in list(skipped) {
        println!("Left out of the file: {}", path.as_str().unwrap_or_default());
    }
    warnings(&plan["warnings"]);
}

fn warnings(v: &Value) {
    for w in list(v) {
        println!("Note: {}", w.as_str().unwrap_or_default());
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{Move, move_result};
    use serde_json::json;

    #[test]
    fn a_move_keeps_its_export_unless_everything_came_over() {
        let bot = json!({"name": "Research"});
        assert_eq!(move_result(&json!({"bots": [bot], "failed": []})), Move::Moved);
        assert_eq!(move_result(&json!({"bots": [bot]})), Move::Moved, "an answer without the list");
        assert_eq!(move_result(&json!({"bots": [bot], "failed": ["Ops"]})), Move::Partial(vec!["Ops"]));
        assert_eq!(move_result(&json!({"bots": [], "failed": ["Ops"]})), Move::NothingMoved);
    }
}
