//! Whether a browser script a plan thread runs (`ego-browser nodejs`) only browses: the runtime is a full Node.js
//! with `require` and the file system, so a script may run only when it has no way to reach them. It fails closed: a
//! token list of the script, then rules that refuse anything that could reach Node itself, write a file, or build a
//! name or an option at run time. Browsing, reading pages, clicking and screenshots into the temporary folder pass.

/// Names a script may not use at all, as a name or a property: what reaches Node, the module system or the global
/// object (`require`, `process`, `this`, `arguments`…), runs a string as code (`eval`, `Function`, `constructor`),
/// makes an object whose keys are built at run time (`parse`, `fromEntries`, `assign`, `json`…), or writes a file
/// through the browser's API (`path`, `saveAs`, `setFiles`, `cdp`). Script strings equal to one are refused too, and so
/// is every name starting with `__` (the runtime's own hooks).
const BLOCKED: [&str; 50] = [
    "import",
    "require",
    "module",
    "exports",
    "process",
    "global",
    "globalThis",
    "this",
    "arguments",
    "callee",
    "caller",
    "eval",
    "Function",
    "constructor",
    "prototype",
    "__proto__",
    "Reflect",
    "Proxy",
    "with",
    "class",
    "WebAssembly",
    "prepareStackTrace",
    "getOwnPropertyDescriptor",
    "getOwnPropertyDescriptors",
    "getOwnPropertyNames",
    "getOwnPropertySymbols",
    "getPrototypeOf",
    "setPrototypeOf",
    "defineProperty",
    "defineProperties",
    "fromEntries",
    "entries",
    "values",
    "groupBy",
    "assign",
    "parse",
    "json",
    "Response",
    "Request",
    "ego",
    "cdp",
    "path",
    "saveAs",
    "setFiles",
    "setInputFiles",
    "waitForFileChooser",
    "fromCodePoint",
    "Deno",
    "Bun",
    "fromCharCode",
];

/// Words after which a `/` starts a regular expression and a `[` an array, as in JavaScript.
const KEYWORDS: [&str; 16] = [
    "return",
    "typeof",
    "case",
    "do",
    "else",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "instanceof",
    "yield",
    "await",
    "const",
    "let",
];

/// Calls whose options may write a file (`screenshot`'s `path`, `fetch`'s `saveAs`): their options must be written
/// out in the call, never spread or passed as a value made elsewhere.
const WRITING_CALLS: [&str; 2] = ["screenshot", "fetch"];

/// Calls that open an address: it must be a plain string in the call, so no script reaches a `file:` address built
/// at run time.
const OPENING_CALLS: [&str; 2] = ["goto", "newPage"];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Name(String),
    Num,
    /// A string, or a template with no `${…}`.
    Str(String),
    /// A template with `${…}` (its parts are the tokens up to [`Tok::TemplateEnd`]).
    Template,
    TemplateEnd,
    Punct(&'static str),
}

impl Tok {
    /// Whether the token ends a value, so a `/` after it divides and a `[` after it reads a property.
    fn ends_value(&self) -> bool {
        match self {
            Self::Name(name) => !KEYWORDS.contains(&name.as_str()),
            Self::Num | Self::Str(_) | Self::TemplateEnd => true,
            Self::Punct(p) => matches!(*p, ")" | "]" | "}" | "++" | "--"),
            Self::Template => false,
        }
    }

    fn is(&self, punct: &str) -> bool {
        matches!(self, Self::Punct(p) if *p == punct)
    }
}

/// Whether `script` only browses (see the module docs).
pub fn only_browses(script: &str) -> bool {
    lex(script).is_some_and(|tokens| check(&tokens))
}

/// Punctuation, longest first so `?.` and `...` win over `?` and `.`.
const PUNCTS: [&str; 22] = [
    "...", "?.", "=>", "++", "--", "(", ")", "[", "]", "{", "}", ";", ",", ":", "?", ".", "=", "+", "-", "*", "%", "!",
];

/// The script's tokens, or `None` for anything the lexer doesn't fully understand: a `\` or a character outside
/// strings and comments it doesn't know, an escape in a string (`\x70ath` spells `path`), an unclosed string, a `/`
/// right after `)` or `}` (which JavaScript reads as a regular expression or a division by what comes before).
fn lex(script: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = script.chars().collect();
    let mut tokens: Vec<Tok> = Vec::new();
    // Open `${`: the `{` depth inside each, so its `}` goes back to the template.
    let mut templates: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let rest = |n: usize| chars.get(i + n).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && rest(1) == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && rest(1) == Some('*') {
            let end = (i + 2..chars.len().saturating_sub(1)).find(|&j| chars[j] == '*' && chars[j + 1] == '/')?;
            i = end + 2;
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
            match tokens.last() {
                Some(last) if last.is(")") || last.is("}") => return None,
                Some(last) if last.ends_value() => {
                    tokens.push(Tok::Punct("/"));
                    i += 1;
                }
                _ => i = regex(&chars, i + 1)?,
            }
        } else if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                i += 1;
            }
            tokens.push(Tok::Name(chars[start..i].iter().collect()));
        } else if c.is_ascii_digit() || (c == '.' && rest(1).is_some_and(|n| n.is_ascii_digit())) {
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_') {
                i += 1;
            }
            tokens.push(Tok::Num);
        } else if let Some(p) = PUNCTS.iter().find(|p| p.chars().enumerate().all(|(n, pc)| rest(n) == Some(pc))) {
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

/// A string's text from `start` (after its opening `quote`) and where it ends; `None` when it is unclosed, runs over a
/// line, or holds an escape that spells a character by number (`\x`, `\u`, `\0`…).
fn string(chars: &[char], start: usize, quote: char) -> Option<(String, usize)> {
    let mut text = String::new();
    let mut i = start;
    loop {
        match *chars.get(i)? {
            '\n' => return None,
            '\\' => {
                let escaped = *chars.get(i + 1)?;
                if escaped == 'x' || escaped == 'u' || escaped.is_ascii_digit() || escaped == '\n' {
                    return None;
                }
                text.push(escaped);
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
/// [`Tok::Template`], its text parts and the tokens of its `${…}` parts, then [`Tok::TemplateEnd`].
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
                let escaped = *chars.get(i + 1)?;
                if escaped == 'x' || escaped == 'u' || escaped.is_ascii_digit() {
                    return None;
                }
                text.push(escaped);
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
                tokens.push(Tok::Str(text));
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

/// The rules over the script's tokens (see [`BLOCKED`], [`WRITING_CALLS`], [`OPENING_CALLS`]).
fn check(tokens: &[Tok]) -> bool {
    // Each open `[`: whether it may be a computed key (`{[k]: v}`), which must not end in `]:`.
    let mut brackets: Vec<bool> = Vec::new();
    for (n, token) in tokens.iter().enumerate() {
        let prev = n.checked_sub(1).map(|p| &tokens[p]);
        let next = tokens.get(n + 1);
        match token {
            Tok::Name(name) | Tok::Str(name) if BLOCKED.contains(&name.as_str()) => return false,
            // The runtime's own hooks (`__egoEvaluateScript`, `__dirname`…) and Node's (`__proto__`).
            Tok::Name(name) if name.starts_with("__") => return false,
            Tok::Str(text) if refused_text(text) => return false,
            Tok::Name(name)
                if WRITING_CALLS.contains(&name.as_str()) && !options_written_out(name, &tokens[n + 1..]) =>
            {
                return false;
            }
            Tok::Name(name) if OPENING_CALLS.contains(&name.as_str()) && !address_written_out(&tokens[n + 1..]) => {
                return false;
            }
            Tok::Punct("[") => {
                // A property read by a computed name: only a number (`rows[0]`), never a name built at run time.
                let read = prev.is_some_and(|p| p.ends_value() || p.is("?."));
                if read && !(matches!(next, Some(Tok::Num)) && tokens.get(n + 2).is_some_and(|t| t.is("]"))) {
                    return false;
                }
                brackets.push(prev.is_some_and(|p| p.is("{") || p.is(",")));
            }
            Tok::Punct("]") => {
                let key = brackets.pop();
                if key == Some(true) && next.is_some_and(|t| t.is(":") || t.is("=")) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// Whether a string's text names a local file (`file:`) or Codync's own data folder.
fn refused_text(text: &str) -> bool {
    text.to_ascii_lowercase().contains("file:") || super::classify::may_name_data_folder(text)
}

/// Whether call `name`'s arguments (`after` starts at its `(`) write the options out: no spread, and the options
/// argument (`screenshot`'s first, `fetch`'s second) absent or an object literal. A use that isn't a call passes.
fn options_written_out(name: &str, after: &[Tok]) -> bool {
    let Some(args) = call_args(after) else { return !after.first().is_some_and(|t| t.is("(")) };
    if args.iter().flatten().any(|t| t.is("...")) {
        return false;
    }
    let index = usize::from(name == "fetch");
    args.get(index).is_none_or(|arg| arg.first().is_some_and(|t| t.is("{")))
}

/// Whether an opening call's address (`after` starts at its `(`) is a plain string, alone or with options.
fn address_written_out(after: &[Tok]) -> bool {
    let Some(args) = call_args(after) else { return !after.first().is_some_and(|t| t.is("(")) };
    args.first().is_none_or(|arg| matches!(arg.as_slice(), [Tok::Str(_)]))
}

/// A call's top-level arguments (`after` starts at its `(`), each as its tokens; `None` when `after` isn't a call or
/// its `)` is missing (which [`check`] can't see past, so it refuses).
fn call_args(after: &[Tok]) -> Option<Vec<Vec<Tok>>> {
    if !after.first()?.is("(") {
        return None;
    }
    let (mut args, mut arg, mut depth) = (Vec::new(), Vec::new(), 0usize);
    for token in &after[1..] {
        match token {
            Tok::Punct("(" | "[" | "{") | Tok::Template => depth += 1,
            Tok::Punct(")") if depth == 0 => {
                if !arg.is_empty() {
                    args.push(arg);
                }
                return Some(args);
            }
            Tok::Punct(")" | "]" | "}") | Tok::TemplateEnd => depth = depth.checked_sub(1)?,
            Tok::Punct(",") if depth == 0 => {
                args.push(std::mem::take(&mut arg));
                continue;
            }
            _ => {}
        }
        arg.push(token.clone());
    }
    // Unclosed: refused by an empty argument that isn't an object or a string.
    Some(vec![vec![Tok::Punct("unclosed")]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsing_scripts_pass() {
        for script in [
            r#"const task = await taskSpace("inspect example page");
const page = task.page("p1");
await page.goto("https://example.com");
console.log({ taskSpaceId: task.spaceId, page: page.label });
console.log(await page.snapshot());"#,
            r#"const page = (await taskSpace("docs")).page("p1");
await page.goto('https://docs.rs/tokio', { waitUntil: "load", timeout: 20000 });
await page.click("loc=role:link[name='Runtime']", { label: "open runtime docs" });
const rows = await page.evaluate(() => [...document.querySelectorAll("h2")].map((h) => h.textContent));
console.log(rows[0], rows.length / 2);
console.log(await page.screenshot({ fullPage: true }));
// a comment with path and eval in it
console.log(`found ${rows.length} headings`);"#,
            "help(\"page.click\")",
            r#"const t = await taskSpace("x"); await t.finish({ keep: [] });"#,
            r#"const re = /a\/b[/]c/g; console.log(re.test("a/b/c"), 10 / 2);"#,
            r"const a = cond ? [1] : [2]; const [first] = a; console.log(first);",
            r#"const r = await page.fetch("https://api.example.com/x", { method: "GET" }); console.log(r.status);"#,
        ] {
            assert!(only_browses(script), "{script}");
        }
    }

    #[test]
    fn reaching_node_or_running_strings_is_refused() {
        for script in [
            r#"const fs = await import("node:fs/promises"); await fs.writeFile("/repo/x", "y");"#,
            r#"require("fs").writeFileSync("/repo/x", "y")"#,
            "process.exit(1)",
            "this.process.exit(1)",
            "(function () { return this })().process",
            "globalThis.require",
            "eval(code)",
            "new Function(code)()",
            "(() => {}).constructor",
            r#"(() => {})["con" + "structor"]("return 1")()"#,
            r#"const k = "con" + "structor"; const f = (() => {})[k];"#,
            r"const { [k]: f } = () => {};",
            r"Reflect.get(obj, k)",
            r"Object.getPrototypeOf(f)",
            r"function f() { return arguments.callee.caller }",
            r"ego.anything()",
            r#"__egoEvaluateScript("x")"#,
            r#"x["\x70ath"]"#,
            r#"const s = "eval";"#,
            r"const s = eval;",
            "with (obj) { f() }",
            "class A { [k] = 1 }",
            r#"const o = JSON.parse('{"a":1}')"#,
            "Object.fromEntries(pairs)",
            "Object.assign({}, x)",
            r"await new Response(s).json()",
        ] {
            assert!(!only_browses(script), "{script}");
        }
    }

    #[test]
    fn writing_files_is_refused() {
        for script in [
            r#"await page.screenshot({ path: "/repo/x.png" })"#,
            r#"await page.screenshot({ "path": "/repo/x.png" })"#,
            "await page.screenshot(opts)",
            "await page.screenshot({ ...opts })",
            r#"await page.screenshot(await page.evaluate("({})"))"#,
            r#"await page.fetch("https://x", { saveAs: "/repo/x" })"#,
            r#"await page.fetch("https://x", opts)"#,
            r#"await page.fetch("https://x", { ...opts })"#,
            r#"await download.saveAs("/repo/x")"#,
            r#"await page.setInputFiles("input", ["/etc/hosts"])"#,
            r#"await page.cdp("Page.setDownloadBehavior", {})"#,
        ] {
            assert!(!only_browses(script), "{script}");
        }
    }

    #[test]
    fn local_files_and_built_addresses_are_refused() {
        for script in [
            r#"await page.goto("file:///etc/hosts")"#,
            r#"await page.goto("FILE:///etc/hosts")"#,
            r"await page.goto(url)",
            r#"await page.goto("fi" + "le:///etc/hosts")"#,
            r"await page.goto(`https://${host}/x`)",
            r#"await page.goto("https://x/?q=~/.codync/token")"#,
        ] {
            assert!(!only_browses(script), "{script}");
        }
        assert!(only_browses(r"await page.goto(`https://example.com/a`, { timeout: 5000 })"));
    }

    #[test]
    fn what_the_lexer_cant_tell_apart_is_refused() {
        for script in [
            r"if (x) /'/.test(s); eval(c); '",
            "const a = (b + c) / 2",
            "x = 'unclosed",
            "x = `unclosed ${a}",
            "/* unclosed",
            "x = a # b",
        ] {
            assert!(!only_browses(script), "{script}");
        }
    }
}
