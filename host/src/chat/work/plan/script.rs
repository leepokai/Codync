//! Whether a browser script a plan thread runs (`ego-browser nodejs`) only browses: the runtime is a full Node.js
//! with `require` and the file system, so a script may run only when it has no way to reach them. It fails closed: a
//! token list of the script ([`lex`]), then rules that refuse anything that could reach Node itself, write a file, or build a
//! name or an option at run time. Browsing, reading pages, clicking and screenshots into the temporary folder pass.

mod lex;

use lex::{Tok, ends_value, lex};

/// Names a script may not use at all, as a name or a property: what reaches Node, the module system or the global
/// object (`require`, `process`, `this`, `arguments`…), runs a string as code (`eval`, `Function`, `constructor`),
/// makes an object whose keys are built at run time (`parse`, `fromEntries`, `assign`, `json`…), or writes a file
/// through the browser's API (`path`, `saveAs`, `setFiles`, `cdp`), takes a method off its object (`bind`, `call`,
/// `apply`), or speaks to a server past the page (`WebSocket`, `EventSource`, `XMLHttpRequest`, a `Worker`). Script
/// strings equal to one are refused too, and so is every name starting with `__` (the runtime's own hooks).
const BLOCKED: [&str; 61] = [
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
    "bind",
    "call",
    "apply",
    "groups",
    "WebSocket",
    "WebSocketStream",
    "EventSource",
    "XMLHttpRequest",
    "Worker",
    "SharedWorker",
    "importScripts",
];

/// Calls whose options may write a file (`screenshot`'s `path`, `fetch`'s `saveAs`): only called right where they are
/// named, their options written out in the call, never spread or passed as a value made elsewhere.
const WRITING_CALLS: [&str; 2] = ["screenshot", "fetch"];

/// Calls that open an address: only called right where they are named, the address a plain `http(s):` string in the
/// call, so no script reaches a `file:` address built at run time.
const OPENING_CALLS: [&str; 2] = ["goto", "newPage"];

/// Whether `script` only browses (see the module docs).
pub fn only_browses(script: &str) -> bool {
    lex(script).is_some_and(|tokens| check(&tokens))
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
            // Node's own `fetch` (the page's is `page.fetch`).
            Tok::Name(name) if name == "fetch" && !prev.is_some_and(|p| p.is(".")) => return false,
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
                let read = ends_value(&tokens[..n]) != Some(false) || prev.is_some_and(|p| p.is("?."));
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

/// Whether a string's text names a local file (`file:`) or Codync's own data folder, once the control characters an
/// address parser drops (`fi\tle:`) are out.
fn refused_text(text: &str) -> bool {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    text.to_ascii_lowercase().contains("file:") || super::classify::may_name_data_folder(&text)
}

/// Whether call `name`'s arguments (`after` starts at its `(`) write the options out: no spread, and the options
/// argument (`screenshot`'s first, `fetch`'s second) absent or an object literal. A use that isn't a call is refused.
fn options_written_out(name: &str, after: &[Tok]) -> bool {
    let Some(args) = call_args(after) else { return false };
    if args.iter().flatten().any(|t| t.is("...")) {
        return false;
    }
    let index = usize::from(name == "fetch");
    args.get(index).is_none_or(|arg| object_literal(arg))
}

/// Whether `arg` is one object literal and nothing else: its first `{` closes on its last token, so no operator or
/// call after it (`{} && …`) can stand in for the options.
fn object_literal(arg: &[Tok]) -> bool {
    if !arg.first().is_some_and(|t| t.is("{")) {
        return false;
    }
    let mut depth = 0isize;
    for (n, token) in arg.iter().enumerate() {
        depth += isize::from(nesting(token));
        if depth == 0 {
            return n + 1 == arg.len();
        }
    }
    false
}

/// How a token changes the bracket depth: +1 for an opener (a template's `${` too), -1 for a closer.
fn nesting(token: &Tok) -> i8 {
    match token {
        Tok::Punct("(" | "[" | "{") | Tok::Template => 1,
        Tok::Punct(")" | "]" | "}") | Tok::TemplateEnd => -1,
        _ => 0,
    }
}

/// Whether an opening call's address (`after` starts at its `(`) is a plain `http(s):` string, alone or with options.
/// A use that isn't a call is refused.
fn address_written_out(after: &[Tok]) -> bool {
    let Some(args) = call_args(after) else { return false };
    args.first().is_none_or(|arg| matches!(arg.as_slice(), [Tok::Str(url)] if web_address(url)))
}

/// Whether `url` is an `http:` or `https:` address with nothing an address parser would drop.
fn web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && !url.chars().any(|c| c.is_control() || c == ' ')
}

/// A call's top-level arguments (`after` starts at its `(`), each as its tokens; `None` when `after` isn't a call or
/// closes more than it opens. An unclosed call (which [`check`] can't see past) is one argument no rule accepts.
fn call_args(after: &[Tok]) -> Option<Vec<Vec<Tok>>> {
    if !after.first()?.is("(") {
        return None;
    }
    let (mut args, mut arg, mut depth) = (Vec::new(), Vec::new(), 0usize);
    for token in &after[1..] {
        if depth == 0 && token.is(")") {
            if !arg.is_empty() {
                args.push(arg);
            }
            return Some(args);
        }
        if depth == 0 && token.is(",") {
            args.push(std::mem::take(&mut arg));
            continue;
        }
        depth = depth.checked_add_signed(isize::from(nesting(token)))?;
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
            r#"0..constructor.constructor("return process")()"#,
            "0x1.constructor",
            "0o7.constructor",
            "0b1.constructor",
            r#"010.constructor.constructor("return process")()"#,
            r#"01. in / constructor.constructor("return process")() / 1"#,
            "01.\nin / x / 1",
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
            r#"await page.screenshot?.(await page.evaluate("({pa" + "th: '/repo/src/x.png'})"))"#,
            "const s = page.screenshot.bind(page); await s(opts)",
            "await page.screenshot.call(page, opts)",
            "await (page.screenshot)(opts)",
            r#"await page.fetch?.("https://x", await page.evaluate("({save" + "As: '/repo/x'})"))"#,
            r#"await page.screenshot(/(?<path>.+)/.exec("/repo/x.png").groups)"#,
            r#"await page.screenshot({} && await page.evaluate("({pa" + "th: '/tmp/x.png'})"))"#,
            r"await page.screenshot({} || opts)",
            r#"await page.fetch("https://x", {}.constructor(opts))"#,
            r#"const w = new WebSocket("ws://127.0.0.1:9222/devtools/browser/abc")"#,
            r#"await fetch("https://x")"#,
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
            r#"await page.goto?.("fi" + "le:///etc/hosts")"#,
            r"const { goto: g } = page; await g(u)",
            r#"await page.goto("fi\tle:///Users/me/.cod\tync/token")"#,
            "await page.goto(\"fi\tle:///etc/hosts\")",
            "await page.goto(`fi\\\nle:///etc/hosts`)",
            "await page.goto(`file\n:///etc/hosts`)",
            r#"await page.goto("javascript:alert(1)")"#,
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
            r"const x = /a/ / require('fs').writeFileSync('x','y') / 1",
            r"x = /a/['constr' + 'uctor']",
            r#"const k = "con" + "structor"; x = /a/[k]"#,
            r"({}).in / require('fs').writeFileSync('x','y') / 1",
            r"const of = 1; of / require('fs').writeFileSync('x','y') / 1",
            r#"const of = () => 1; const k = "con" + "structor"; const F = of[k]; F("return typeof process")()"#,
            r#"const o = {of: 8}; o.of /console.log("ran-inside-regex")/ 1"#,
            "console.log(1) // c\rrequire(\"fs\").writeFileSync(\"x\",\"y\")",
            "console.log(1) // c\u{2028}require(\"fs\").writeFileSync(\"x\",\"y\")",
            "<!-- `\nrequire('fs').writeFileSync('x','y')\n<!-- `",
            "x = 1\n--> `\nrequire('fs')\n`",
            r"`${/'/}${require('fs').writeFileSync('x','y')}`",
        ] {
            assert!(!only_browses(script), "{script}");
        }
    }
}
