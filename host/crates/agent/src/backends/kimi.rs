//! Kimi Code's `kimi` and the archived Kimi CLI that also installed a `kimi`.

use std::io::Read;
use std::path::Path;

/// How much of a `kimi` is read to tell which one it is: Kimi Code's installer reads as much.
const SNIFF_BYTES: u64 = 4096;

/// `path` is the archived Kimi CLI (Moonshot's Python `kimi-cli`, replaced by Kimi Code), told apart as Kimi Code's
/// installer does before renaming it to `kimi-legacy`: its launcher names the `kimi_cli` package near the top.
// ponytail: its standalone binary (a GitHub release) and uv's Windows `kimi.exe` launcher don't name it there, and
// run as Kimi Code would, as they would after Kimi Code's own installer.
pub(super) fn archived(path: &Path) -> bool {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if dirs::home_dir().is_some_and(|home| real.starts_with(home.join(".kimi-code"))) {
        return false;
    }
    let mut head = Vec::new();
    let read = std::fs::File::open(&real).and_then(|file| file.take(SNIFF_BYTES).read_to_end(&mut head));
    read.is_ok() && head.windows(b"kimi_cli".len()).any(|w| w == b"kimi_cli")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_python_launcher_is_the_archived_cli_and_kimi_code_is_not() {
        let dir = std::env::temp_dir().join(format!("codync-kimi-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("the fixture folder");
        let legacy = dir.join("legacy");
        std::fs::write(&legacy, "#!/usr/bin/python3\nimport sys\nfrom kimi_cli.cli import main\nsys.exit(main())\n")
            .expect("write the launcher");
        let current = dir.join("current");
        std::fs::write(&current, "#!/usr/bin/env node\nimport { createRequire } from \"node:module\";\n")
            .expect("write the script");
        let (old, new) = (archived(&legacy), archived(&current));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(old, "uv's and pip's `kimi` import kimi_cli");
        assert!(!new, "Kimi Code's npm `kimi`");
        assert!(!archived(&dir.join("missing")));
    }
}
