//! Read only the literal metadata prefix here. Boa parses the complete body in the
//! same async function context in which it will run, including top-level return.
use anyhow::{Context as _, Result, ensure};
use boa_interner::Interner;
use boa_parser::{Lexer, lexer::token::TokenKind, source::ReadChar};

struct Chars<'a>(std::str::Chars<'a>);

impl ReadChar for Chars<'_> {
    fn next_char(&mut self) -> std::io::Result<Option<u32>> {
        Ok(self.0.next().map(u32::from))
    }
}

const INVALID: &str = "This script couldn't be read";

pub(super) struct Part<'a> {
    pub text: &'a str,
    pub start: usize,
    pub end: usize,
    pub line: u32,
}

pub(super) fn tokens(source: &str) -> impl Iterator<Item = Result<Part<'_>>> {
    let mut lexer = Lexer::new(Chars(source.chars()));
    let mut interner = Interner::default();
    // Boa uses UTF-16 offsets, including both units of a supplementary code point.
    let mut offsets = Vec::with_capacity(source.len() + 1);
    for (at, ch) in source.char_indices() {
        offsets.extend(std::iter::repeat_n(at, ch.len_utf16()));
    }
    offsets.push(source.len());
    std::iter::from_fn(move || {
        loop {
            let token = match lexer.next(&mut interner) {
                Ok(t) => t?,
                Err(_) => return Some(Err(anyhow::anyhow!(INVALID))),
            };
            match token.kind() {
                TokenKind::LineTerminator => continue,
                TokenKind::TemplateMiddle(_) | TokenKind::RegularExpressionLiteral(..) => {
                    return Some(Err(anyhow::anyhow!(INVALID)));
                }
                _ => {}
            }
            let span = token.linear_span();
            let start = offsets.get(span.start().pos()).copied()?;
            let end = offsets.get(span.end().pos()).copied()?;
            return Some(Ok(Part { text: &source[start..end], start, end, line: token.start_group().line_number() }));
        }
    })
}

pub(in crate::workflows) fn parts(source: &str) -> Result<(&str, &str)> {
    let mut input = tokens(source);
    for expected in ["export", "const", "meta", "=", "{"] {
        ensure!(input.next().context(INVALID)??.text == expected, INVALID);
    }
    let mut depth = 1;
    for token in input {
        let token = token?;
        match token.text {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let (head, body) = source.split_at(token.end);
            return Ok((head, body.trim_start().strip_prefix(';').unwrap_or(body)));
        }
    }
    anyhow::bail!(INVALID)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comments_and_unicode_in_meta_do_not_change_the_script_boundary() {
        let source = "// 🦀\nexport const meta = {name:'你好 }',phases:[{title:'}'}]};return 3";
        let (head, body) = parts(source).unwrap();
        assert!(head.ends_with("]}"));
        assert_eq!(body, "return 3");
        let first = tokens(source).next().unwrap().unwrap();
        assert_eq!(first.line, 2);
        assert_eq!(&source[first.start..first.end], "export");
    }
}
