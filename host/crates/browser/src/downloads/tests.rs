use super::*;

fn event(method: &str, params: serde_json::Value) -> Event {
    Event { method: method.to_owned(), session: None, params }
}

#[tokio::test(start_paused = true)]
async fn a_download_is_waited_for_and_keeps_a_plain_name() {
    let downloads = Arc::new(Downloads { folder: "/d".into(), list: Mutex::default(), changes: watch::channel(0).0 });
    for (guid, name) in [("a", "report.pdf"), ("b", "../../.zshrc"), ("c", "..")] {
        downloads.heard(&event("Browser.downloadWillBegin", json!({"guid": guid, "suggestedFilename": name})));
    }
    let names: Vec<_> = downloads.all().into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["report.pdf", ".zshrc", "download"]);
    let going = downloads.ended(0, Duration::from_secs(1)).await.unwrap();
    assert_eq!(going.state, State::Going, "it takes longer than was waited");
    let later = downloads.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let done = json!({"guid": "a", "state": "completed"});
        later.heard(&event("Browser.downloadProgress", done));
    });
    let done = downloads.ended(0, Duration::from_secs(10)).await.unwrap();
    assert_eq!((done.state, downloads.file(&done)), (State::Done, PathBuf::from("/d/a")));
    assert!(downloads.ended(9, Duration::from_secs(1)).await.is_none());
}
