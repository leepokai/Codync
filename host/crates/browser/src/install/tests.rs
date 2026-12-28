use super::*;

#[test]
fn every_platform_has_two_pinned_downloads() {
    for name in ["macos-aarch64", "macos-x86_64", "linux-aarch64", "linux-x86_64", "windows-x86_64"] {
        let platform = PINS.platforms.get(name).unwrap_or_else(|| panic!("{name}"));
        for (asset, version) in [(&platform.agent_browser, &PINS.agent_browser), (&platform.chrome, &PINS.chrome)] {
            assert!(asset.url.starts_with("https://") && asset.url.contains(version.as_str()), "{}", asset.url);
            assert!(asset.sha256.len() == 64 && asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{name}");
            assert!(asset.size > 1 << 20, "{name}");
        }
    }
    assert!(supported());
}

/// Serves `body` once to whoever asks; its address.
async fn serving(body: &'static [u8]) -> String {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/chrome.zip", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.read(&mut [0; 4096]).await;
        let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(body).await.unwrap();
    });
    url
}

fn temp() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-browser-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn downloaded(size: u64, sha256: String) -> Option<Failure> {
    let (dir, http) = (temp(), reqwest::Client::new());
    let asset = Asset { url: serving(b"a browser").await, size, sha256 };
    let result = download(&asset, &dir.join("file"), &http, &|_| ()).await;
    std::fs::remove_dir_all(dir).unwrap();
    result.err().map(|e| Failure::of(&e).unwrap())
}

#[tokio::test]
async fn a_download_that_isnt_the_pinned_one_is_refused() {
    let right = hex(&Sha256::digest(b"a browser"));
    assert_eq!(downloaded(9, right.clone()).await, None);
    assert_eq!(downloaded(9, "0".repeat(64)).await, Some(Failure::Checksum), "other content");
    assert_eq!(downloaded(5, right).await, Some(Failure::Checksum), "longer than it should be");
}

#[test]
fn a_full_disk_says_so() {
    let full = disk(std::io::ErrorKind::StorageFull.into(), Failure::Unpack);
    assert_eq!(Failure::of(&full), Some(Failure::DiskFull));
    let other = disk(std::io::ErrorKind::PermissionDenied.into(), Failure::Unpack);
    assert_eq!(Failure::of(&other), Some(Failure::Unpack));
    let unpacking = zip::result::ZipError::Io(std::io::ErrorKind::StorageFull.into());
    assert_eq!(Failure::of(&unpack_failed(unpacking.into())), Some(Failure::DiskFull), "while unpacking");
}

#[test]
fn other_versions_and_half_installs_are_deleted() {
    let root = temp();
    for name in [folder(&root), root.join("0.1.0-100.0"), root.join(".staging-x")] {
        std::fs::create_dir_all(name).unwrap();
    }
    std::fs::write(root.join(".DS_Store"), "a file the system left").unwrap();
    remove_others(&root).unwrap();
    let left: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(left, [folder(&root)]);
    assert!(installed(&root).is_none(), "no mark: it was cut short");
    std::fs::remove_dir_all(root).unwrap();
}
