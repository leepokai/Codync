//! `host.log`: which lines it gets and how it's kept. The policy: docs/guides/logging.md.

use crate::environment::Environment;
use crate::hub::Hub;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Past this `host.log` moves to `host.log.1`, at start or at the next look while the host runs.
const MAX_LOG: u64 = 10 * 1024 * 1024;
/// How often a running host looks at its log's size.
const LOOK: Duration = Duration::from_mins(10);

/// The crates whose lines go to `host.log`.
const CRATES: [&str; 3] = ["codync_host", "codync_agent", "codync_network"];

/// Decisions, lifecycle and errors (`info` and up) in every build; dev builds add the high-frequency `debug`
/// lines. `RUST_LOG` overrides both.
fn default_filter(env: Environment) -> String {
    let level = match env {
        Environment::Main => "info",
        Environment::Dev => "debug",
    };
    CRATES.map(|c| format!("{c}={level}")).join(",")
}

/// Starts logging to stdout, which the service sends to `host.log` (launchd, `codync-hostw`, the dev app)
/// or the journal (systemd).
pub fn init() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| default_filter(Environment::current()).into()),
        )
        // A failed log write would be reported with `eprintln!`, which panics when stderr is gone
        // too (a closed terminal, a full disk): a log line must never take a task down.
        .log_internal_errors(false)
        .init();
}

/// Keeps `host.log` under [`MAX_LOG`] with one previous file: the service holds it open as stdout in append
/// mode, so it's copied to `host.log.1` and emptied in place (a rename would leave stdout on the old file). The size it
/// had, when it was over and is empty now.
// ponytail: a line written between the copy and the emptying is lost; a log the host opens itself would keep it.
pub fn rotate(log: &Path) -> std::io::Result<Option<u64>> {
    let size = match std::fs::metadata(log) {
        Ok(file) => file.len(),
        // Started by hand, its lines on the terminal.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if size <= MAX_LOG {
        return Ok(None);
    }
    // The copy is best effort: the cap holds even when `host.log.1` can't be written (a full disk).
    let _ = std::fs::copy(log, log.with_extension("log.1"));
    std::fs::OpenOptions::new().write(true).open(log)?.set_len(0)?;
    Ok(Some(size))
}

/// Keeps the log under its cap while the host runs: a host up for weeks, or one stuck repeating a line, never reaches
/// the next start's [`rotate`] (#1117: 3.8 GB).
pub async fn rotate_loop(hub: Arc<Hub>) {
    let mut look = tokio::time::interval(LOOK);
    loop {
        look.tick().await;
        let log = crate::service::data_dir().join("host.log");
        let properties = match tokio::task::spawn_blocking(move || rotate(&log)).await {
            Ok(Ok(Some(size))) => {
                let megabytes = size / (1024 * 1024);
                tracing::info!(megabytes, "moved a full host.log to host.log.1");
                serde_json::json!({"outcome": "moved", "megabytes": megabytes})
            }
            Ok(Err(error)) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't empty a full host.log");
                serde_json::json!({"outcome": "failed"})
            }
            Ok(Ok(None)) | Err(_) => continue,
        };
        let properties = properties.as_object().cloned().unwrap_or_default();
        crate::analytics::capture(&hub, crate::analytics::Event::HostLogRotated, properties);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_filters_parse() {
        for env in [Environment::Main, Environment::Dev] {
            assert!(tracing_subscriber::EnvFilter::try_new(default_filter(env)).is_ok());
        }
    }

    #[test]
    fn a_full_log_keeps_one_previous_file() {
        let dir = std::env::temp_dir().join(format!("codync-logging-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("host.log");
        std::fs::write(&log, "small").unwrap();
        let _ = rotate(&log);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "small", "under the cap: untouched");
        assert!(!dir.join("host.log.1").exists());

        let full = vec![b'a'; usize::try_from(MAX_LOG).unwrap() + 1];
        std::fs::write(&log, &full).unwrap();
        std::fs::write(dir.join("host.log.1"), "older").unwrap();
        let _ = rotate(&log);
        assert_eq!(std::fs::metadata(&log).unwrap().len(), 0);
        assert_eq!(std::fs::read(dir.join("host.log.1")).unwrap(), full, "the previous file replaces the older");

        std::fs::remove_file(dir.join("host.log.1")).unwrap();
        std::fs::create_dir(dir.join("host.log.1")).unwrap();
        std::fs::write(&log, &full).unwrap();
        let _ = rotate(&log);
        assert_eq!(std::fs::metadata(&log).unwrap().len(), 0, "emptied even when the copy fails");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
