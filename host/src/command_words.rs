//! Splitting a line into words the way this computer's shell does: a Unix shell's rules (quotes, a backslash escapes)
//! on macOS and Linux, and on Windows command-line rules where backslashes stay literal except when escaping `"`.

/// `line`'s words by this computer's rules; `None` for an unclosed quote.
pub fn split(line: &str) -> Option<Vec<String>> {
    if cfg!(windows) { windows(line) } else { shlex::split(line) }
}

/// Windows command-line words (`CommandLineToArgvW` backslash rules): separated by whitespace outside double quotes,
/// backslashes stay literal except immediately before `"` (`2n` backslashes + `"` -> `n` backslashes and toggles
/// quotes; `2n + 1` backslashes + `"` -> `n` backslashes and a literal `"`). `None` for an unclosed quote.
fn windows(line: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quoted, mut started, mut slashes) = (vec![], String::new(), false, false, 0usize);
    for c in line.chars() {
        if c == '\\' {
            slashes += 1;
            started = true;
            continue;
        }
        if c == '"' {
            word.extend(std::iter::repeat_n('\\', slashes / 2));
            if slashes % 2 == 1 {
                word.push('"');
            } else {
                quoted = !quoted;
            }
            slashes = 0;
            started = true;
            continue;
        }
        word.extend(std::iter::repeat_n('\\', slashes));
        slashes = 0;
        if c.is_whitespace() && !quoted {
            if started {
                words.push(std::mem::take(&mut word));
                started = false;
            }
        } else {
            word.push(c);
            started = true;
        }
    }
    word.extend(std::iter::repeat_n('\\', slashes));
    if started {
        words.push(word);
    }
    (!quoted).then_some(words)
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_words_keep_their_backslashes_and_quoted_spaces() {
        let words = super::windows(r#"C:\Users\O'Brien\a.png "C:\My Files\b c.txt" --empty "" C:\Dir\"#);
        assert_eq!(
            words,
            Some(vec![
                r"C:\Users\O'Brien\a.png".to_owned(),
                r"C:\My Files\b c.txt".to_owned(),
                "--empty".to_owned(),
                String::new(),
                r"C:\Dir\".to_owned(),
            ])
        );
        assert_eq!(
            super::windows(r#"node -e "require(\"./server.js\")""#),
            Some(vec!["node".to_owned(), "-e".to_owned(), r#"require("./server.js")"#.to_owned()])
        );
        assert_eq!(
            super::windows(r#"\\server\share\tool.exe "\\server\share\my tool.exe" "C:\Dir\\" \"quoted\" \\"""#),
            Some(vec![
                r"\\server\share\tool.exe".to_owned(),
                r"\\server\share\my tool.exe".to_owned(),
                r"C:\Dir\".to_owned(),
                r#""quoted""#.to_owned(),
                r"\".to_owned(),
            ])
        );
        assert_eq!(super::windows("   "), Some(vec![]));
        assert_eq!(super::windows(r#""C:\open"#), None);
        assert_eq!(super::windows(r#""C:\Dir\""#), None);
    }

    #[cfg(unix)]
    #[test]
    fn unix_words_keep_their_shell_quoting() {
        let words = super::split(r#"/opt/my\ tools/x 'a b' "c\"d""#);
        assert_eq!(words, Some(vec!["/opt/my tools/x".to_owned(), "a b".to_owned(), "c\"d".to_owned()]));
    }
}
