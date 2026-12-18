use super::split_command;

#[test]
fn a_windows_path_keeps_its_backslashes() {
    let split = split_command(r#""C:\Program Files\x.exe" --dir C:\Tools"#, None).expect("split");
    let words = (Some(r"C:\Program Files\x.exe".to_owned()), vec!["--dir".to_owned(), r"C:\Tools".to_owned()]);
    assert_eq!(split, words);

    let bare = split_command(r"C:\nonexistent\codync\server.exe", None).expect("split");
    assert_eq!(bare, (Some(r"C:\nonexistent\codync\server.exe".to_owned()), vec![]));
}
