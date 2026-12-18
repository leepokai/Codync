//! Splitting a line into words the way this computer's shell does: a Unix shell's rules (quotes, a backslash escapes)
//! on macOS and Linux, and on Windows a backslash stays, being the path separator.

/// `line`'s words by this computer's rules; `None` for an unclosed quote.
pub fn split(line: &str) -> Option<Vec<String>> {
    if cfg!(windows) { windows(line) } else { shlex::split(line) }
}

/// Windows words: separated by spaces, one with spaces in double quotes, a backslash part of the word (`C:\Tools\x.exe`).
/// `None` for an unclosed quote.
pub fn windows(line: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quoted) = (vec![], String::new(), false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    (!quoted).then_some(words)
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_words_keep_their_backslashes_and_quoted_spaces() {
        let words = super::windows(r#"C:\Users\me\a.png "C:\My Files\b c.txt""#);
        assert_eq!(words, Some(vec![r"C:\Users\me\a.png".to_owned(), r"C:\My Files\b c.txt".to_owned()]));
        assert_eq!(super::windows(r#""C:\open"#), None);
    }
}
