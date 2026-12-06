//! Controlled, local-only workspace reads for previews. No plugin dependencies, no writes.

use crate::api::devices::Caller;
use crate::api::str_arg;
use crate::hub::Hub;
use anyhow::Result;
use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_RAW_BYTES: usize = 16 * 1024 * 1024;
const MAX_FILES: usize = 500;
const MAX_DEPTH: usize = 4;
const MAX_ENTRIES: usize = 20_000;
const MAX_DIRS: usize = 2_000;

#[derive(Debug)]
pub(crate) enum Error {
    BadRequest(String),
    Forbidden(String),
    NotFound(String),
    TooLarge(String),
    Internal(String),
}

impl Error {
    fn status(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "badRequest",
            Self::Forbidden(_) => "forbidden",
            Self::NotFound(_) => "notFound",
            Self::TooLarge(_) => "tooLarge",
            Self::Internal(_) => "internal",
        }
    }

    pub(super) fn http_status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub(crate) fn category(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::Forbidden(_) => "forbidden",
            Self::NotFound(_) => "not_found",
            Self::TooLarge(_) => "too_large",
            Self::Internal(_) => "internal",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {}",
            self.status(),
            match self {
                Self::BadRequest(message)
                | Self::Forbidden(message)
                | Self::NotFound(message)
                | Self::TooLarge(message)
                | Self::Internal(message) => message,
            }
        )
    }
}

impl std::error::Error for Error {}

/// Local-only preview methods. They read a bot's bound workspace, never the chat upload store.
pub async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, body: &Value) -> Result<Option<Value>> {
    if !matches!(caller, Caller::Local) {
        return Ok(None);
    }
    let read: fn(&Hub, &Value) -> std::result::Result<Value, Error> = match method {
        "previewFiles" => list_files,
        "previewRead" => read_text,
        "previewRaw" => read_raw,
        _ => return Ok(None),
    };
    let hub = Arc::clone(hub);
    let body = body.clone();
    let value = tokio::task::spawn_blocking(move || read(&hub, &body)).await??;
    Ok(Some(value))
}

fn sensitive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with('.')
        || lower == "node_modules"
        || lower == "target"
        || matches!(
            lower.as_str(),
            "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "credentials"
                | "credentials.json"
                | ".env"
                | "token"
                | "token.json"
                | "secrets.json"
                | "private.key"
        )
        || Path::new(&lower)
            .extension()
            .is_some_and(|ext| matches!(ext.to_str(), Some("pem" | "key" | "p12" | "keystore")))
}

fn relative_parts(raw: &str, allow_empty: bool) -> std::result::Result<Vec<String>, Error> {
    if raw.contains('\0') {
        return Err(Error::BadRequest("path has a null byte".into()));
    }
    let path = Path::new(raw);
    if path.is_absolute()
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || (raw.as_bytes().get(1) == Some(&b':') && raw.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
    {
        return Err(Error::Forbidden("absolute paths are not allowed".into()));
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let part = part.to_string_lossy().into_owned();
                if part == ".git" || sensitive(&part) {
                    return Err(Error::Forbidden("sensitive path segment".into()));
                }
                parts.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::Forbidden("path escapes the workspace".into()));
            }
        }
    }
    if parts.is_empty() && !allow_empty {
        return Err(Error::BadRequest("`relativePath` is required".into()));
    }
    Ok(parts)
}

fn disallowed_root(path: &Path) -> bool {
    if path.parent().is_none() {
        return true;
    }
    if let Some(home) = dirs::home_dir().and_then(|home| fs::canonicalize(home).ok())
        && (path == home || path.starts_with(home.join(".codync")))
    {
        return true;
    }
    let lower = path.to_string_lossy().to_ascii_lowercase();
    windows_system_root(path)
        || ["/etc", "/usr", "/bin", "/sbin", "/lib", "/lib64", "/boot", "/dev", "/proc", "/sys", "/root", "/run"]
            .iter()
            .any(|prefix| lower == *prefix || lower.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/')))
}

fn windows_system_root(path: &Path) -> bool {
    let mut lower = path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("\\\\?\\") {
        lower = rest.to_owned();
    }
    let root = lower.trim_end_matches('\\');
    [r"c:\windows", r"c:\program files", r"c:\program files (x86)", r"c:\programdata"]
        .iter()
        .any(|prefix| root == *prefix || root.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('\\')))
}

fn safe_root(path: &Path, allow_data_dir: bool) -> std::result::Result<PathBuf, Error> {
    let canonical = fs::canonicalize(path).map_err(|e| Error::Forbidden(format!("workspace unavailable: {e:#}")))?;
    if !canonical.is_dir() {
        return Err(Error::Forbidden("workspace root is not a previewable folder".into()));
    }
    let data = fs::canonicalize(crate::service::data_dir()).ok();
    let inside_data = data.as_ref().is_some_and(|data| canonical.starts_with(data));
    let blocked = if inside_data { !allow_data_dir } else { disallowed_root(&canonical) };
    if blocked {
        return Err(Error::Forbidden("workspace root is not a previewable folder".into()));
    }
    Ok(canonical)
}

fn workspace_root(hub: &Hub, bot_id: &str) -> std::result::Result<PathBuf, Error> {
    let row = hub
        .store
        .bot(bot_id)
        .map_err(|e| Error::Internal(format!("could not read bot: {e:#}")))?
        .filter(|row| !row.deleted)
        .ok_or_else(|| Error::NotFound(format!("unknown bot `{bot_id}`")))?;
    if row.config.is_group() || row.config.is_group_chat() {
        return Err(Error::Forbidden("group workspaces are not previewable here".into()));
    }
    let project = row.config.projects.first().map(String::as_str).unwrap_or_default().trim();
    if !project.is_empty() {
        let path = PathBuf::from(project);
        if !path.is_absolute() {
            return Err(Error::Forbidden("workspace root must be absolute".into()));
        }
        return safe_root(&path, false);
    }
    let own = crate::agent::workspace::own_folder(&row.config)
        .ok_or_else(|| Error::BadRequest(format!("bot `{bot_id}` has no bound workspace")))?;
    let canonical = safe_root(&own, true)?;
    let expected_parent = if row.config.plain && row.config.is_thread() {
        crate::service::data_dir().join("threads")
    } else {
        crate::service::data_dir().join("bots").join(row.config.owner())
    };
    let expected_parent =
        fs::canonicalize(expected_parent).map_err(|e| Error::Forbidden(format!("workspace unavailable: {e:#}")))?;
    if canonical.file_name() != own.file_name() || canonical.parent() != Some(expected_parent.as_path()) {
        return Err(Error::Forbidden("bot workspace resolved outside its own folder".into()));
    }
    Ok(canonical)
}

fn resolve_target(root: &Path, parts: &[String]) -> std::result::Result<PathBuf, Error> {
    let mut target = root.to_path_buf();
    for part in parts {
        target.push(part);
        let meta = fs::symlink_metadata(&target).map_err(|_| Error::NotFound("file unavailable".into()))?;
        if meta.file_type().is_symlink() {
            return Err(Error::Forbidden("symlinks are not permitted in workspace access".into()));
        }
        let real = fs::canonicalize(&target).map_err(|_| Error::NotFound("file unavailable".into()))?;
        if !real.starts_with(root) {
            return Err(Error::Forbidden("symlink escapes the workspace".into()));
        }
    }
    let canonical = fs::canonicalize(&target).map_err(|_| Error::NotFound("file unavailable".into()))?;
    if !canonical.starts_with(root) {
        return Err(Error::Forbidden("path escapes the workspace".into()));
    }
    Ok(canonical)
}

fn list_files(hub: &Hub, body: &Value) -> std::result::Result<Value, Error> {
    let bot_id = str_arg(body, "botId").map_err(|_| Error::BadRequest("`botId` is required".into()))?;
    let prefix = body["prefix"].as_str().unwrap_or_default();
    let parts = relative_parts(prefix, true)?;
    let root = workspace_root(hub, bot_id)?;
    let start = if parts.is_empty() { root.clone() } else { resolve_target(&root, &parts)? };
    if !fs::symlink_metadata(&start).map_err(|e| Error::Internal(format!("{e:#}")))?.is_dir() {
        return Err(Error::BadRequest("workspace prefix is not a directory".into()));
    }
    let mut files = Vec::new();
    let mut dirs = VecDeque::from([(start, parts, 0_usize)]);
    let mut visited_entries = 0_usize;
    let mut visited_dirs = 0_usize;
    'walk: while let Some((dir, parent, depth)) = dirs.pop_front() {
        if files.len() >= MAX_FILES || visited_dirs >= MAX_DIRS {
            break;
        }
        visited_dirs += 1;
        let mut entries = Vec::new();
        let mut budget_hit = false;
        for entry in fs::read_dir(&dir).map_err(|e| Error::Internal(format!("{e:#}")))? {
            if visited_entries >= MAX_ENTRIES {
                budget_hit = true;
                break;
            }
            visited_entries += 1;
            if let Ok(entry) = entry {
                entries.push(entry);
            }
        }
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if files.len() >= MAX_FILES {
                break 'walk;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if sensitive(&name) {
                continue;
            }
            let meta = match fs::symlink_metadata(entry.path()) {
                Ok(meta) if !meta.file_type().is_symlink() => meta,
                _ => continue,
            };
            let mut rel = parent.clone();
            rel.push(name.clone());
            if meta.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    dirs.push_back((entry.path(), rel, depth + 1));
                }
            } else if meta.is_file() {
                files.push(json!({
                    "name": name,
                    "relativePath": rel.join("/"),
                    "kind": kind_of(&name),
                    "size": meta.len(),
                }));
            }
        }
        if budget_hit || visited_entries >= MAX_ENTRIES {
            break;
        }
    }
    Ok(json!({"files": files}))
}

fn kind_of(name: &str) -> &'static str {
    let extension = Path::new(name).extension().and_then(|v| v.to_str()).unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "pdf" => "pdf",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => "image",
        "md" | "markdown" | "txt" | "csv" | "tsv" | "html" | "htm" | "json" | "yaml" | "yml" => "document",
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "swift" | "kt" | "java" | "c" | "cpp" | "sh" => "code",
        _ => "other",
    }
}

fn local_target(hub: &Hub, body: &Value) -> std::result::Result<(PathBuf, Vec<String>, String), Error> {
    let bot_id = str_arg(body, "botId").map_err(|_| Error::BadRequest("`botId` is required".into()))?;
    let raw = str_arg(body, "relativePath").map_err(|_| Error::BadRequest("`relativePath` is required".into()))?;
    let parts = relative_parts(raw, false)?;
    let name = parts.last().cloned().unwrap_or_default();
    let root = workspace_root(hub, bot_id)?;
    let path = resolve_target(&root, &parts)?;
    Ok((path, parts, name))
}

fn read_bytes(path: &Path, max: usize) -> std::result::Result<Vec<u8>, Error> {
    let meta = fs::symlink_metadata(path).map_err(|_| Error::NotFound("file unavailable".into()))?;
    if !meta.is_file() {
        return Err(Error::BadRequest("not a file".into()));
    }
    let file = fs::File::open(path).map_err(|_| Error::NotFound("file unavailable".into()))?;
    let opened = file.metadata().map_err(|e| Error::Internal(format!("{e:#}")))?;
    if !opened.is_file() {
        return Err(Error::BadRequest("not a file".into()));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes).map_err(|e| Error::Internal(format!("{e:#}")))?;
    if bytes.len() > max {
        return Err(Error::TooLarge(format!("file exceeds {max} bytes")));
    }
    Ok(bytes)
}

fn read_text(hub: &Hub, body: &Value) -> std::result::Result<Value, Error> {
    let (path, parts, name) = local_target(hub, body)?;
    if !matches!(kind_of(&name), "document" | "code") {
        return Err(Error::BadRequest("file is not text previewable".into()));
    }
    let bytes = read_bytes(&path, MAX_TEXT_BYTES)?;
    let content = String::from_utf8(bytes).map_err(|_| Error::BadRequest("file is not valid UTF-8 text".into()))?;
    Ok(json!({"relativePath": parts.join("/"), "kind": kind_of(&name), "content": content}))
}

fn read_raw(hub: &Hub, body: &Value) -> std::result::Result<Value, Error> {
    let (path, parts, name) = local_target(hub, body)?;
    let bytes = read_bytes(&path, MAX_RAW_BYTES)?;
    let mut digest = String::with_capacity(64);
    for byte in crate::remote::crypto::sha256(&[&bytes]) {
        let _ = write!(digest, "{byte:02x}");
    }
    Ok(json!({
        "relativePath": parts.join("/"),
        "kind": kind_of(&name),
        "mime": mime_of(&name),
        "encoding": "base64",
        "sha256": digest,
        "data": STANDARD.encode(bytes),
    }))
}

fn mime_of(name: &str) -> &'static str {
    match kind_of(name) {
        "pdf" => "application/pdf",
        "image" => {
            let extension = Path::new(name).extension().and_then(|v| v.to_str()).unwrap_or_default();
            match extension.to_ascii_lowercase().as_str() {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "svg" => "image/svg+xml",
                _ => "application/octet-stream",
            }
        }
        "document" | "code" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        root: PathBuf,
        hub: Arc<Hub>,
    }

    impl Fixture {
        fn project(root: &Path) -> Self {
            fs::create_dir_all(root).unwrap();
            let store = crate::store::Store::open(Path::new(":memory:")).unwrap();
            let bot: crate::store::BotConfig = serde_json::from_value(json!({
                "id": "preview-bot",
                "name": "Preview",
                "backend": "claude",
                "projects": [root],
            }))
            .unwrap();
            store.save_bot(&bot).unwrap();
            Self::new(root, store)
        }

        fn own(root: &Path, id: &str, workspace: &Path) -> Self {
            let store = crate::store::Store::open(Path::new(":memory:")).unwrap();
            let bot: crate::store::BotConfig = serde_json::from_value(json!({
                "id": id,
                "name": "Preview",
                "backend": "claude",
                "cwd": workspace,
            }))
            .unwrap();
            store.save_bot(&bot).unwrap();
            Self::new(root, store)
        }

        fn new(root: &Path, store: crate::store::Store) -> Self {
            let hub = Hub::new(
                store,
                "test".into(),
                crate::remote::identity::Identity::load_or_create(root).unwrap(),
                "token".into(),
                0,
            );
            Self { root: root.to_path_buf(), hub }
        }

        fn body(method: &str) -> Value {
            json!({
                "botId": if method == "own" { "own-bot" } else { "preview-bot" },
                "relativePath": "nested/report.md",
            })
        }
    }

    #[test]
    fn rejects_absolute_parent_and_sensitive_paths() {
        assert!(relative_parts("/etc/passwd", false).is_err());
        assert!(relative_parts("a/../../b", false).is_err());
        assert_eq!(relative_parts("a/./b.md", false).unwrap(), vec!["a".to_string(), "b.md".to_string()]);
        assert!(relative_parts(".env", false).is_err());
        assert!(relative_parts("node_modules/pkg", false).is_err());
        assert!(relative_parts("id_rsa", false).is_err());
        assert_eq!(relative_parts("", true).unwrap(), Vec::<String>::new());
        assert!(relative_parts("", false).is_err());
    }

    #[test]
    fn classifies_preview_kinds_and_binary_mime() {
        assert_eq!(kind_of("README.md"), "document");
        assert_eq!(kind_of("main.rs"), "code");
        assert_eq!(kind_of("shot.png"), "image");
        assert_eq!(kind_of("paper.pdf"), "pdf");
        assert_eq!(mime_of("paper.pdf"), "application/pdf");
        assert_eq!(mime_of("shot.png"), "image/png");
        assert_eq!(mime_of("blob.bin"), "application/octet-stream");
    }

    #[test]
    fn rejects_symlink_escapes() {
        let root = std::env::temp_dir().join(format!("codync-preview-{}", uuid::Uuid::new_v4()));
        let outside = std::env::temp_dir().join(format!("codync-outside-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "secret").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
            let result = resolve_target(&fs::canonicalize(&root).unwrap(), &["escape".into(), "secret.txt".into()]);
            assert!(matches!(result, Err(Error::Forbidden(_))));
        }
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn windows_system_roots_are_blocked() {
        assert!(windows_system_root(Path::new(r"C:\Windows\System32")));
        assert!(windows_system_root(Path::new(r"\\?\C:\Windows\System32")));
        assert!(windows_system_root(Path::new(r"C:\Program Files\App")));
        assert!(windows_system_root(Path::new(r"\\?\C:\Program Files\App")));
        assert!(windows_system_root(Path::new(r"C:\ProgramData\App")));
        assert!(windows_system_root(Path::new(r"\\?\C:\ProgramData\App")));
        assert!(!windows_system_root(Path::new(r"C:\Users\me\project")));
    }

    #[tokio::test]
    async fn listing_stops_at_the_file_limit() {
        let root = std::env::temp_dir().join(format!("codync-preview-limit-{}", uuid::Uuid::new_v4()));
        let fixture = Fixture::project(&root);
        for index in 0..=MAX_FILES {
            fs::write(root.join(format!("file-{index:03}.txt")), b"x").unwrap();
        }
        let listed = call(
            &fixture.hub,
            &Caller::Local,
            "previewFiles",
            &json!({
                "botId": "preview-bot",
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(listed["files"].as_array().unwrap().len(), MAX_FILES);
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn project_roots_and_own_folders_stay_inside_their_bound_workspace() {
        let root = std::env::temp_dir().join(format!("codync-preview-root-{}", uuid::Uuid::new_v4()));
        let project = Fixture::project(&root);
        fs::create_dir_all(project.root.join("nested")).unwrap();
        fs::write(project.root.join("nested/report.md"), "hello").unwrap();
        let read = call(
            &project.hub,
            &Caller::Local,
            "previewRead",
            &json!({
                "botId": "preview-bot",
                "relativePath": "nested/report.md",
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(read["relativePath"], "nested/report.md");
        assert_eq!(read["kind"], "document");
        assert_eq!(read["content"], "hello");

        let listed = call(
            &project.hub,
            &Caller::Local,
            "previewFiles",
            &json!({
                "botId": "preview-bot",
                "prefix": "nested",
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(listed["files"][0]["relativePath"], "nested/report.md");
        assert_eq!(listed["files"][0]["kind"], "document");

        let expected = crate::agent::workspace::path("own-bot");
        let own = Fixture::own(&root, "own-bot", &expected);
        fs::create_dir_all(expected.join("nested")).unwrap();
        fs::write(expected.join("nested/report.md"), "own").unwrap();
        let read = call(&own.hub, &Caller::Local, "previewRead", &Fixture::body("own")).await.unwrap().unwrap();
        assert_eq!(read["relativePath"], "nested/report.md");
        assert_eq!(read["content"], "own");
        let listed = call(
            &own.hub,
            &Caller::Local,
            "previewFiles",
            &json!({
                "botId": "own-bot",
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(listed["files"][0]["relativePath"], "nested/report.md");
        assert_eq!(listed["files"][0]["kind"], "document");
        let raw = call(&own.hub, &Caller::Local, "previewRaw", &Fixture::body("own")).await.unwrap().unwrap();
        assert_eq!(raw["relativePath"], "nested/report.md");
        assert_eq!(raw["encoding"], "base64");
        assert_eq!(raw["data"], STANDARD.encode(b"own"));
        fs::remove_dir_all(root).unwrap();
        let _ = fs::remove_dir_all(expected);
    }

    #[tokio::test]
    async fn large_text_and_raw_files_are_rejected_without_reading_them() {
        let root = std::env::temp_dir().join(format!("codync-preview-size-{}", uuid::Uuid::new_v4()));
        let fixture = Fixture::project(&root);
        fs::write(root.join("huge.txt"), vec![b'x'; MAX_TEXT_BYTES + 1]).unwrap();
        let error = call(
            &fixture.hub,
            &Caller::Local,
            "previewRead",
            &json!({
                "botId": "preview-bot",
                "relativePath": "huge.txt",
            }),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("tooLarge"), "{error}");

        fs::write(root.join("huge.bin"), vec![b'y'; MAX_RAW_BYTES + 1]).unwrap();
        let error = call(
            &fixture.hub,
            &Caller::Local,
            "previewRaw",
            &json!({
                "botId": "preview-bot",
                "relativePath": "huge.bin",
            }),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("tooLarge"), "{error}");
        fs::write(root.join("blob.bin"), [0, 159, 146, 150]).unwrap();
        let error = call(
            &fixture.hub,
            &Caller::Local,
            "previewRead",
            &json!({"botId": "preview-bot", "relativePath": "blob.bin"}),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("not text previewable"), "{error}");
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn preview_methods_are_local_only() {
        let root = std::env::temp_dir().join(format!("codync-preview-local-{}", uuid::Uuid::new_v4()));
        let fixture = Fixture::project(&root);
        let remote = Caller::Device { key: "phone".into(), scopes: vec![crate::store::Scope::Control] };
        for method in ["previewFiles", "previewRead", "previewRaw"] {
            assert!(call(&fixture.hub, &remote, method, &json!({"botId": "preview-bot"})).await.unwrap().is_none());
            assert!(crate::api::devices::permit(&remote, method).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preview_errors_keep_their_http_status() {
        let forbidden = anyhow::Error::new(Error::Forbidden("no".into()));
        assert_eq!(crate::api::error_status(&forbidden).0, StatusCode::FORBIDDEN);
        let missing = anyhow::Error::new(Error::NotFound("missing".into()));
        assert_eq!(crate::api::error_status(&missing).0, StatusCode::NOT_FOUND);
        let large = anyhow::Error::new(Error::TooLarge("large".into()));
        assert_eq!(crate::api::error_status(&large).0, StatusCode::PAYLOAD_TOO_LARGE);
    }
}
