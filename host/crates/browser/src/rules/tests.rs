use super::*;
use serde_json::json;

fn folder() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("codync-browser-rules-{}", uuid::Uuid::new_v4()));
    let uploads = root.join("up");
    std::fs::create_dir_all(&uploads).unwrap();
    std::fs::write(uploads.join("cv.pdf"), "x").unwrap();
    std::fs::write(root.join("secret"), "x").unwrap();
    (root, uploads)
}

#[test]
fn only_web_addresses_open() {
    let (root, uploads) = folder();
    for (url, opens) in [
        ("https://example.com", true),
        ("HTTP://127.0.0.1:3000/", true),
        ("about:blank", true),
        ("data:text/html,hi", true),
        ("file:///etc/hosts", false),
        (" \u{1}FiLe:///etc/hosts", false),
        ("fi\tle:///etc/hosts", false),
        ("view-source:file:///etc/hosts", false),
        ("chrome://settings", false),
        ("about:version", false),
        ("javascript:1", false),
        ("/etc/hosts", false),
        ("", false),
    ] {
        for method in ["Page.navigate", "Target.createTarget", "Network.loadNetworkResource"] {
            let opens = opens || (url.is_empty() && method == "Target.createTarget");
            assert_eq!(check(method, &json!({"url": url}), &uploads).is_ok(), opens, "{method} {url:?}");
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn files_come_from_the_folder_of_the_host() {
    let (root, uploads) = folder();
    let staged = uploads.join("cv.pdf");
    let around = uploads.join("..").join("secret");
    for (file, allowed) in [(&staged, true), (&root.join("secret"), false), (&around, false)] {
        let given = json!({"files": [file]});
        assert_eq!(check("DOM.setFileInputFiles", &given, &uploads).is_ok(), allowed, "{}", file.display());
        let dragged = json!({"data": {"files": [&staged, file]}});
        assert_eq!(check("Input.dispatchDragEvent", &dragged, &uploads).is_ok(), allowed, "{}", file.display());
    }
    assert!(check("Input.dispatchDragEvent", &json!({"data": {"items": []}}), &uploads).is_ok());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn what_goes_around_the_rules_is_unknown() {
    for method in ["Page.navigate", "Runtime.evaluate", "Browser.getVersion"] {
        assert!(known(method), "{method}");
    }
    for method in [
        "Browser.close",
        "Browser.grantPermissions",
        "Browser.setDownloadBehavior",
        "Extensions.loadUnpacked",
        "Fetch.enable",
        "Page.setDownloadBehavior",
        "SystemInfo.getInfo",
        "Target.sendMessageToTarget",
        "session.status",
        "",
    ] {
        assert!(!known(method), "{method}");
    }
}

#[test]
fn nothing_the_user_types_is_told_while_they_have_the_browser() {
    for event in [
        "Network.requestWillBeSent",
        "Runtime.consoleAPICalled",
        "Runtime.bindingCalled",
        "Page.screencastFrame",
        "Page.downloadWillBegin",
        "Page.windowOpen",
    ] {
        assert!(!told_while_held(event), "{event}");
    }
    for method in ["Runtime.evaluate", "Page.captureScreenshot", "Accessibility.getFullAXTree", "Input.insertText"] {
        assert!(!allowed_while_held(method), "{method}");
    }
    assert!(told_while_held("Target.attachedToTarget") && allowed_while_held("Page.enable"));
}
