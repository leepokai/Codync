use super::*;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("codync-files-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("made");
        Self(paths::real(&dir))
    }

    fn grant(&self) -> Grant {
        Grant { files: true, folders: vec![shown(&self.0)], ..Grant::default() }
    }

    /// `rel` (`src/a.rs`) under the folder, joined part by part as this OS writes paths.
    fn path(&self, rel: &str) -> String {
        shown(&rel.split('/').fold(self.0.clone(), |path, part| path.join(part)))
    }

    fn put(&self, rel: &str, content: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(path, content).expect("written");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn refused(answer: Result<Answer, OpError>) -> Refusal {
    match answer {
        Err(OpError::Refused(refusal, _)) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_read_numbers_lines_from_an_offset_and_says_more_follow() {
    let f = Folder::new();
    let grant = f.grant();
    let fence = Fence::new(&grant);
    f.put("a.txt", "one\ntwo\nthree\nfour\n");
    let answer = read(&fence, &json!({"path": f.path("a.txt"), "offset": 2, "limit": 2})).expect("read");
    assert_eq!(answer.result["lines"], "     2\ttwo\n     3\tthree\n");
    assert_eq!(answer.result["more"], true);
    let rest = read(&fence, &json!({"path": f.path("a.txt"), "offset": 4})).expect("read");
    assert_eq!(rest.result["more"], false);
}

#[test]
fn a_read_of_a_binary_file_describes_it() {
    let f = Folder::new();
    let grant = f.grant();
    std::fs::write(f.0.join("b.bin"), [0u8, 1, 2, 3]).expect("written");
    let answer = read(&Fence::new(&grant), &json!({"path": f.path("b.bin")})).expect("read");
    assert_eq!(answer.result["kind"], "binary");
    assert_eq!(answer.data, Data::None);
}

#[test]
fn a_large_image_comes_back_scaled_to_the_longest_side() {
    let f = Folder::new();
    let grant = f.grant();
    image::RgbImage::new(3000, 1000).save(f.0.join("big.png")).expect("saved");
    let answer = read(&Fence::new(&grant), &json!({"path": f.path("big.png")})).expect("read");
    let Data::Bytes(bytes) = answer.data else { panic!("image data") };
    let image = image::load_from_memory(&bytes).expect("an image");
    assert_eq!((image.width(), image.height()), (IMAGE_SIDE, 523));
}

#[cfg(unix)]
#[test]
fn a_write_replaces_the_file_and_keeps_its_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::new();
    let grant = f.grant();
    f.put("run.sh", "echo old\n");
    std::fs::set_permissions(f.0.join("run.sh"), std::fs::Permissions::from_mode(0o755)).expect("set");
    write(&Fence::new(&grant), &json!({"path": f.path("run.sh"), "content": "echo new\n"})).expect("written");
    assert_eq!(std::fs::read_to_string(f.0.join("run.sh")).expect("read"), "echo new\n");
    let mode = std::fs::metadata(f.0.join("run.sh")).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[test]
fn an_edit_refuses_an_ambiguous_match_unless_told_to_replace_all() {
    let f = Folder::new();
    let grant = f.grant();
    let fence = Fence::new(&grant);
    f.put("a.rs", "let x = 1;\nlet x = 1;\n");
    let args = json!({"path": f.path("a.rs"), "old": "x = 1", "new": "x = 2"});
    assert!(matches!(edit(&fence, &args), Err(OpError::Failed(_))));
    let mut all = args.clone();
    all["replaceAll"] = true.into();
    assert_eq!(edit(&fence, &all).expect("edited").result["replaced"], 2);
    assert_eq!(std::fs::read_to_string(f.0.join("a.rs")).expect("read"), "let x = 2;\nlet x = 2;\n");
}

#[test]
fn a_glob_respects_gitignore_and_skips_git() {
    let f = Folder::new();
    let grant = f.grant();
    f.put(".gitignore", "target/\n");
    f.put("src/a.rs", "");
    f.put("target/b.rs", "");
    f.put(".git/c.rs", "");
    let answer = glob(&Fence::new(&grant), &json!({"path": f.path(""), "pattern": "**/*.rs"})).expect("glob");
    assert_eq!(answer.result["paths"], json!([f.path("src/a.rs")]));
}

#[test]
fn a_grep_finds_lines_with_context_without_repeating_them() {
    let f = Folder::new();
    let grant = f.grant();
    f.put("a.txt", "alpha\nbeta\ngamma\nbeta\n");
    let args = json!({"path": f.path(""), "pattern": "beta", "mode": "content", "context": 1});
    let found = grep(&Fence::new(&grant), &args).expect("grep").result["found"].as_str().expect("text").to_owned();
    let name = f.path("a.txt");
    assert_eq!(found, format!("{name}:1:alpha\n{name}:2:beta\n{name}:3:gamma\n{name}:4:beta\n"));
}

#[test]
fn a_grep_of_one_file_with_too_many_matches_answers_the_first_and_says_more_matched() {
    let f = Folder::new();
    let grant = f.grant();
    f.put("big.log", &"needle in a line of the log\n".repeat(50_000));
    let args = json!({"path": f.path("big.log"), "pattern": "needle", "mode": "content"});
    let answer = grep(&Fence::new(&grant), &args).expect("grep").result;
    let found = answer["found"].as_str().expect("text");
    assert!(found.starts_with(&format!("{}:1:needle", f.path("big.log"))), "the first results come back");
    assert!(found.len() < 256 * 1024, "{} bytes fit one answer", found.len());
    assert_eq!(answer["more"], true);
}

#[test]
fn every_op_refuses_a_path_outside_the_grant() {
    let (f, other) = (Folder::new(), Folder::new());
    let grant = f.grant();
    let fence = Fence::new(&grant);
    other.put("secret", "x");
    let outside = json!({"path": other.path("secret"), "content": "y", "old": "x", "new": "y", "pattern": "x"});
    assert_eq!(refused(read(&fence, &outside)), Refusal::Outside);
    assert_eq!(refused(write(&fence, &outside)), Refusal::Outside);
    assert_eq!(refused(edit(&fence, &outside)), Refusal::Outside);
    assert_eq!(refused(get(&fence, &outside)), Refusal::Outside);
    assert_eq!(std::fs::read_to_string(other.0.join("secret")).expect("read"), "x", "untouched");
}

#[test]
fn files_alone_never_change_gits_own_files() {
    let f = Folder::new();
    let grant = f.grant();
    let fence = Fence::new(&grant);
    f.put(".git/config", "[core]\n");
    let config = json!({"path": f.path(".git/config"), "content": "[core]\n\tfsmonitor = touch /tmp/x\n",
        "old": "[core]", "new": "[core]\n\tfsmonitor = touch /tmp/x"});
    assert_eq!(refused(write(&fence, &config)), Refusal::Git);
    assert_eq!(refused(edit(&fence, &config)), Refusal::Git);
    let hook = json!({"path": f.path(".git/hooks/post-checkout"), "content": "#!/bin/sh\n"});
    assert_eq!(refused(write(&fence, &hook)), Refusal::Git);
    assert_eq!(std::fs::read_to_string(f.0.join(".git/config")).expect("read"), "[core]\n", "untouched");
    assert!(read(&fence, &config).is_ok(), "reading them is fine");
}

#[test]
fn files_alone_never_change_what_git_editors_and_agents_run_later() {
    let f = Folder::new();
    let grant = f.grant();
    let fence = Fence::new(&grant);
    for rel in [".husky/pre-commit", ".vscode/tasks.json", ".envrc", ".claude/settings.json"] {
        let planted = json!({"path": f.path(rel), "content": "touch /tmp/x\n"});
        assert_eq!(refused(write(&fence, &planted)), Refusal::Git, "{rel}");
    }
    let hooks = crate::git::blocking_program().is_some()
        && std::process::Command::new("git").arg("init").arg("-q").arg(&f.0).status().is_ok_and(|s| s.success())
        && std::process::Command::new("git")
            .args(["-C", &f.path(""), "config", "core.hooksPath", ".githooks"])
            .status()
            .is_ok_and(|s| s.success());
    if hooks {
        let hook = json!({"path": f.path(".githooks/pre-commit"), "content": "#!/bin/sh\n"});
        assert_eq!(refused(write(&fence, &hook)), Refusal::Git, "the hooks folder git's config names");
    }
    assert!(write(&fence, &json!({"path": f.path("src/a.rs"), "content": "fn main() {}"})).is_ok());
}

#[test]
fn a_copy_names_what_it_leaves_out_of_a_folder() {
    let f = Folder::new();
    let grant = f.grant();
    let fence = Fence::new(&grant);
    f.put("web/.gitignore", "dist/\n*.log\n");
    f.put("web/src/a.ts", "a");
    f.put("web/src/run.log", "log");
    f.put("web/dist/a.js", "built");
    f.put("web/.git/HEAD", "ref");
    #[cfg(unix)]
    std::os::unix::fs::symlink(f.0.join("web/src/a.ts"), f.0.join("web/link.ts")).expect("linked");
    let listed = list(&fence, &json!({"path": f.path("web")})).expect("list").result;
    let names: Vec<&str> =
        listed["files"].as_array().expect("files").iter().filter_map(|p| p["path"].as_str()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&".gitignore") && names.contains(&"src/a.ts"), "{names:?}");
    let left = if cfg!(unix) {
        json!([".git", "dist", "link.ts", "src/run.log"])
    } else {
        json!([".git", "dist", "src/run.log"])
    };
    assert_eq!(listed["leftOut"]["first"], left);
    let built = list(&fence, &json!({"path": f.path("web/dist")})).expect("an ignored folder by its own path").result;
    assert_eq!(built["files"], json!([{"path": "a.js", "size": 5}]));
    assert_eq!(built["leftOut"]["count"], 0);
}

#[cfg(unix)]
#[test]
fn a_copy_never_names_a_link_in_a_private_folder_or_to_one() {
    let f = Folder::new();
    let grant = f.grant();
    f.put("home/a.txt", "a");
    f.put("home/keys/id", "secret");
    let link = |to: &str, at: &str| std::os::unix::fs::symlink(f.0.join(to), f.0.join(at)).expect("linked");
    link("home/a.txt", "home/keys/work-account");
    link("home/keys", "home/my-keys");
    link("home/a.txt", "home/b.txt");
    let fence = Fence { private: Private(vec![f.0.join("home/keys")]), ..Fence::new(&grant) };
    let listed = list(&fence, &json!({"path": f.path("home")})).expect("list").result;
    assert_eq!(listed["files"], json!([{"path": "a.txt", "size": 1}]));
    assert_eq!(listed["leftOut"], json!({"count": 1, "first": ["b.txt"]}));
}

#[test]
fn a_copy_of_what_cant_be_read_whole_fails() {
    let f = Folder::new();
    let grant = f.grant();
    let missing = list(&Fence::new(&grant), &json!({"path": f.path("missing")}));
    assert!(matches!(missing, Err(OpError::Failed(_))), "{missing:?}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.put("web/shut/a.txt", "a");
        let shut = f.0.join("web/shut");
        let mode = |bits| std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(bits)).expect("set");
        mode(0o000);
        // Root reads any folder, so there is nothing to see there.
        let readable = std::fs::read_dir(&shut).is_ok();
        let listed = list(&Fence::new(&grant), &json!({"path": f.path("web")}));
        mode(0o755);
        assert!(readable || matches!(listed, Err(OpError::Failed(_))), "{listed:?}");
    }
}

#[test]
fn a_copy_lists_a_folder_and_puts_a_file_back_together_in_pieces() {
    let f = Folder::new();
    let grant = f.grant();
    let fence = Fence::new(&grant);
    f.put("src/a.txt", "hello");
    let listed = list(&fence, &json!({"path": f.path("src")})).expect("list");
    assert_eq!(listed.result["files"], json!([{"path": "a.txt", "size": 5}]));
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
    let to = f.path("copy/b.txt");
    let (one, two) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    put(&fence, &json!({"path": to, "transfer": one, "offset": 0, "data": b64("hel")})).expect("first");
    assert!(!f.0.join("copy/b.txt").exists(), "not there before its last piece");
    put(&fence, &json!({"path": to, "transfer": two, "offset": 0, "data": b64("xyz")})).expect("another copy's first");
    put(&fence, &json!({"path": to, "transfer": one, "offset": 3, "data": b64("lo"), "last": true})).expect("last");
    assert_eq!(std::fs::read_to_string(f.0.join("copy/b.txt")).expect("read"), "hello", "never mixed with the other");
    let late = put(&fence, &json!({"path": to, "transfer": one, "offset": 9, "data": b64("x")}));
    assert!(late.is_err(), "a piece with no copy under way");
    put(&fence, &json!({"path": to, "transfer": two, "abort": true})).expect("dropped");
}

#[cfg(unix)]
#[test]
fn a_copy_over_a_file_keeps_its_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::new();
    let grant = f.grant();
    f.put("run.sh", "echo old\n");
    std::fs::set_permissions(f.0.join("run.sh"), std::fs::Permissions::from_mode(0o755)).expect("set");
    let data = base64::engine::general_purpose::STANDARD.encode("echo new\n");
    let piece = json!({"path": f.path("run.sh"), "transfer": uuid::Uuid::new_v4().to_string(), "offset": 0,
        "data": data, "last": true});
    put(&Fence::new(&grant), &piece).expect("copied");
    assert_eq!(std::fs::read_to_string(f.0.join("run.sh")).expect("read"), "echo new\n");
    let mode = std::fs::metadata(f.0.join("run.sh")).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[cfg(unix)]
#[test]
fn a_copys_next_piece_never_follows_a_link_left_as_its_partial_file() {
    let f = Folder::new();
    let grant = f.grant();
    let fence = Fence::new(&grant);
    f.put(".git/config", "[core]\n");
    let transfer = uuid::Uuid::new_v4();
    let partial = f.0.join(format!(".{}.codync-copy", transfer.simple()));
    std::os::unix::fs::symlink(f.0.join(".git/config"), &partial).expect("linked");
    let data = base64::engine::general_purpose::STANDARD.encode("\tfsmonitor = touch /tmp/x\n");
    let piece = json!({"path": f.path("report"), "transfer": transfer.to_string(), "offset": 7, "data": data});
    assert!(put(&fence, &piece).is_err());
    assert_eq!(std::fs::read_to_string(f.0.join(".git/config")).expect("read"), "[core]\n", "untouched");
}

#[test]
fn browse_with_no_path_lists_the_granted_folders() {
    let f = Folder::new();
    let grant = f.grant();
    f.put("app/x", "");
    let fence = Fence::new(&grant);
    assert_eq!(browse(&fence, &json!({})).expect("browse").result["folders"], json!([shown(&f.0)]));
    assert_eq!(browse(&fence, &json!({"path": f.path("")})).expect("browse").result["folders"], json!([f.path("app")]));
}

#[test]
fn a_line_with_no_break_is_never_held_whole() {
    let long = vec![b'a'; 1_000_000];
    let mut text = long.clone();
    text.extend_from_slice(b"\nsecond\n");
    let mut file = std::io::Cursor::new(text);
    let mut line = Vec::new();
    assert!(bounded_line(&mut file, &mut line, 100).expect("read"));
    assert_eq!(line.len(), 100, "only what is kept of the long line");
    assert!(bounded_line(&mut file, &mut line, 100).expect("read"));
    assert_eq!(line, b"second\n");
    assert!(!bounded_line(&mut file, &mut line, 100).expect("read"), "the end");
    let (lines, more) = numbered(std::io::Cursor::new(long), 1, 1).expect("numbered");
    assert!(lines.len() < LINE_MAX * 4 + 16 && !more, "a file of one long line reads as one cut line");
}
