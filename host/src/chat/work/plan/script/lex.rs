//! The token list of a browser script, as far as the rules in [`super`] need it: names, strings (with their text),
//! regular expressions, templates and punctuation. Anything it can't read the way JavaScript does is `None`.

/// Reserved words after which a `/` starts a regular expression and a `[` an array, as in JavaScript.
const KEYWORDS: [&str; 12] =
    ["return", "typeof", "case", "do", "else", "in", "new", "delete", "void", "throw", "instanceof", "const"];

/// Words that are a keyword in one place and a plain name in another (`for (x of xs)` / `const of = {}`), so a `/` or
/// a `[` after one can't be told apart.
const EITHER: [&str; 4] = ["of", "let", "yield", "await"];

/// Punctuation, longest first so `?.` and `...` win over `?` and `.`.
const PUNCTS: [&str; 22] = [
    "...", "?.", "=>", "++", "--", "(", ")", "[", "]", "{", "}", ";", ",", ":", "?", ".", "=", "+", "-", "*", "%", "!",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Tok {
    Name(String),
    Num,
    /// A string, or a template with no `${…}` (its value, escapes read).
    Str(String),
    Regex,
    /// A template with `${…}` (its parts are the tokens up to [`Tok::TemplateEnd`]).
    Template,
    TemplateEnd,
    Punct(&'static str),
}

impl Tok {
    pub(super) fn is(&self, punct: &str) -> bool {
        matches!(self, Self::Punct(p) if *p == punct)
    }
}

/// Whether the tokens so far end in a value, so a `/` after them divides and a `[` reads a property; `None` when it
/// can't tell (one of [`EITHER`]).
pub(super) fn ends_value(before: &[Tok]) -> Option<bool> {
    let Some((last, rest)) = before.split_last() else { return Some(false) };
    Some(match last {
        // A property (`x.in`, `x?.of`) is a value whatever its name.
        Tok::Name(_) if rest.last().is_some_and(|t| t.is(".") || t.is("?.")) => true,
        Tok::Name(name) if EITHER.contains(&name.as_str()) => return None,
        Tok::Name(name) => !KEYWORDS.contains(&name.as_str()),
        Tok::Num | Tok::Str(_) | Tok::Regex | Tok::TemplateEnd => true,
        Tok::Punct(p) => matches!(*p, ")" | "]" | "}" | "++" | "--"),
        Tok::Template => false,
    })
}

/// The script's tokens, or `None` for anything the lexer doesn't fully understand: a `\` or a character outside
/// strings and comments it doesn't know, a line end other than `\n` (JavaScript also ends a `//` comment at `\r`,
/// U+2028 and U+2029), an HTML comment (`<!--`, `-->`), an escape that spells a character by number (`\x70ath` spells
/// `path`), an unclosed string, a `/` right after `)` or `}` or one of [`EITHER`] (which JavaScript reads as a regular
/// expression or a division by what comes before), a number with a leading zero (`01`, read as octal) or a name
/// character right after a number (`1constructor`, `0.constructor`).
pub(super) fn lex(script: &str) -> Option<Vec<Tok>> {
    if script.contains(['\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    let chars: Vec<char> = script.chars().collect();
    let mut tokens: Vec<Tok> = Vec::new();
    // Open `${`: the `{` depth inside each, so its `}` goes back to the template.
    let mut templates: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts = |text: &str| text.chars().enumerate().all(|(n, tc)| chars.get(i + n) == Some(&tc));
        if c.is_whitespace() {
            i += 1;
        } else if starts("//") {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if starts("/*") {
            let end = (i + 2..chars.len().saturating_sub(1)).find(|&j| chars[j] == '*' && chars[j + 1] == '/')?;
            i = end + 2;
        } else if starts("<!--") || starts("-->") {
            return None;
        } else if c == '\'' || c == '"' {
            let (text, next) = string(&chars, i + 1, c)?;
            tokens.push(Tok::Str(text));
            i = next;
        } else if c == '`' {
            i = template(&chars, i + 1, &mut tokens, &mut templates, false)?;
        } else if c == '}' && templates.last() == Some(&0) {
            templates.pop();
            i = template(&chars, i + 1, &mut tokens, &mut templates, true)?;
        } else if c == '/' {
            i = slash(&chars, i, &mut tokens)?;
        } else if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len() && is_name_char(chars[i]) {
                i += 1;
            }
            tokens.push(Tok::Name(chars[start..i].iter().collect()));
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            i = number(&chars, i)?;
            tokens.push(Tok::Num);
        } else if let Some(p) = PUNCTS.iter().find(|p| starts(p)) {
            if let Some(depth) = templates.last_mut() {
                match *p {
                    "{" => *depth += 1,
                    "}" => *depth -= 1,
                    _ => {}
                }
            }
            tokens.push(Tok::Punct(p));
            i += p.len();
        } else if "<>&|^~".contains(c) {
            // Comparison and bit operators: one token each is enough to tell values apart.
            tokens.push(Tok::Punct("op"));
            i += 1;
        } else {
            return None;
        }
    }
    templates.is_empty().then_some(tokens)
}

/// Whether `c` may stand in a name after its first character.
fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

/// Where the number at `start` ends, read the way JavaScript reads it, so a property after it (`0..constructor`,
/// `0x1.constructor`) stays its own tokens; `None` for a leading zero before a digit (`01. in` is the octal `01`
/// and a property, not a fraction) or when a name character follows it straight away.
fn number(chars: &[char], start: usize) -> Option<usize> {
    let digits = |mut i: usize, radix: u32| {
        while chars.get(i).is_some_and(|c| c.is_digit(radix) || *c == '_') {
            i += 1;
        }
        i
    };
    let mut i = start;
    let prefixed = chars[i] == '0' && chars.get(i + 1).is_some_and(|c| "xXoObB".contains(*c));
    if prefixed {
        i = digits(i + 2, 16);
    } else {
        if chars[i] == '0' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '_') {
            return None;
        }
        i = digits(i, 10);
        if chars.get(i) == Some(&'.') {
            i = digits(i + 1, 10);
        }
        if chars.get(i).is_some_and(|c| *c == 'e' || *c == 'E') {
            i += 1;
            if chars.get(i).is_some_and(|c| *c == '+' || *c == '-') {
                i += 1;
            }
            i = digits(i, 10);
        }
    }
    if chars.get(i) == Some(&'n') {
        i += 1;
    }
    (!chars.get(i).copied().is_some_and(is_name_char)).then_some(i)
}

/// A `/` at `start` (not a comment): a division after a value, else a regular expression; `None` when what comes
/// before may be read either way. Where lexing goes on.
fn slash(chars: &[char], start: usize, tokens: &mut Vec<Tok>) -> Option<usize> {
    if tokens.last().is_some_and(|last| last.is(")") || last.is("}")) {
        return None;
    }
    if ends_value(tokens)? {
        tokens.push(Tok::Punct("/"));
        return Some(start + 1);
    }
    let end = regex(chars, start + 1)?;
    tokens.push(Tok::Regex);
    Some(end)
}

/// The character the escape at `i` (a `\`) stands for; `None` for one that spells a character by number (`\x`, `\u`,
/// `\0`…) or continues a line.
fn escaped(chars: &[char], i: usize) -> Option<char> {
    match *chars.get(i + 1)? {
        'x' | 'u' | '\n' => None,
        c if c.is_ascii_digit() => None,
        'n' => Some('\n'),
        't' => Some('\t'),
        'r' => Some('\r'),
        'b' => Some('\u{8}'),
        'f' => Some('\u{c}'),
        'v' => Some('\u{b}'),
        c => Some(c),
    }
}

/// A string's text from `start` (after its opening `quote`) and where it ends; `None` when it is unclosed, runs over a
/// line, or holds an escape [`escaped`] refuses.
fn string(chars: &[char], start: usize, quote: char) -> Option<(String, usize)> {
    let mut text = String::new();
    let mut i = start;
    loop {
        match *chars.get(i)? {
            '\n' => return None,
            '\\' => {
                text.push(escaped(chars, i)?);
                i += 2;
            }
            c if c == quote => return Some((text, i + 1)),
            c => {
                text.push(c);
                i += 1;
            }
        }
    }
}

/// A template's text from `start` (after its backtick, or after the `}` of a `${…}` when `continued`) up to its
/// closing backtick or its next `${`; where lexing goes on. A template with no `${…}` is a [`Tok::Str`]; one with is
/// [`Tok::Template`], its text parts each followed by a `${` and the tokens of that part, then [`Tok::TemplateEnd`].
fn template(
    chars: &[char],
    start: usize,
    tokens: &mut Vec<Tok>,
    templates: &mut Vec<usize>,
    continued: bool,
) -> Option<usize> {
    let mut text = String::new();
    let mut i = start;
    loop {
        match *chars.get(i)? {
            '\\' => {
                text.push(escaped(chars, i)?);
                i += 2;
            }
            '`' => {
                tokens.push(Tok::Str(text));
                if continued {
                    tokens.push(Tok::TemplateEnd);
                }
                return Some(i + 1);
            }
            '$' if chars.get(i + 1) == Some(&'{') => {
                if !continued {
                    tokens.push(Tok::Template);
                }
                // The `${` opens an expression: what follows starts a value, as after `(`.
                tokens.extend([Tok::Str(text), Tok::Punct("${")]);
                templates.push(0);
                return Some(i + 2);
            }
            c => {
                text.push(c);
                i += 1;
            }
        }
    }
}

/// Skips a regular expression's body and flags from `start` (after its opening `/`); `None` when it is unclosed.
fn regex(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start;
    let mut class = false;
    loop {
        match *chars.get(i)? {
            '\n' => return None,
            '\\' => i += 2,
            '[' => {
                class = true;
                i += 1;
            }
            ']' => {
                class = false;
                i += 1;
            }
            '/' if !class => break,
            _ => i += 1,
        }
    }
    i += 1;
    while chars.get(i).is_some_and(char::is_ascii_alphabetic) {
        i += 1;
    }
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(script: &str) -> Vec<Tok> {
        lex(script).expect("lexes")
    }

    #[test]
    fn a_regex_is_a_value() {
        assert_eq!(
            names("x = /a/ / b"),
            [Tok::Name("x".into()), Tok::Punct("="), Tok::Regex, Tok::Punct("/"), Tok::Name("b".into())]
        );
    }

    #[test]
    fn a_keyword_after_a_dot_is_a_property() {
        assert_eq!(
            names("o.in / 2"),
            [Tok::Name("o".into()), Tok::Punct("."), Tok::Name("in".into()), Tok::Punct("/"), Tok::Num]
        );
        assert_eq!(names("return /a/"), [Tok::Name("return".into()), Tok::Regex]);
    }

    #[test]
    fn escapes_are_read() {
        assert_eq!(names(r#""a\tb\"c""#), [Tok::Str("a\tb\"c".into())]);
    }

    #[test]
    fn a_template_expression_starts_a_value() {
        assert_eq!(
            names("`a${/b/}c`"),
            [Tok::Template, Tok::Str("a".into()), Tok::Punct("${"), Tok::Regex, Tok::Str("c".into()), Tok::TemplateEnd]
        );
    }

    #[test]
    fn a_property_after_a_number_is_its_own_token() {
        let constructor = || Tok::Name("constructor".into());
        assert_eq!(names("0..constructor"), [Tok::Num, Tok::Punct("."), constructor()]);
        assert_eq!(names("1.5e-3.constructor"), [Tok::Num, Tok::Punct("."), constructor()]);
        assert_eq!(names("0x1F.constructor"), [Tok::Num, Tok::Punct("."), constructor()]);
        assert_eq!(names("0o7.constructor"), [Tok::Num, Tok::Punct("."), constructor()]);
        assert_eq!(names("0b1.constructor"), [Tok::Num, Tok::Punct("."), constructor()]);
        assert_eq!(names("10n + .5"), [Tok::Num, Tok::Punct("+"), Tok::Num]);
        for script in ["1constructor", "01. in", "010.constructor"] {
            assert_eq!(lex(script), None, "{script:?}");
        }
    }

    #[test]
    fn what_reads_two_ways_is_none() {
        for script in ["of / a / 1", "await /a/", "a // b\rc", "a // b\u{2028}c", "<!-- x", "--> x", "`a\\\nb`"] {
            assert_eq!(lex(script), None, "{script:?}");
        }
    }
}
