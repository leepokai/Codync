//! Text layout for the terminal: a Markdown subset to styled lines, and wrapping
//! that counts display width (CJK and emoji take two cells).

use std::collections::HashMap;

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use super::view::theme;

pub fn width(s: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(s)
}

/// Cuts `s` to at most `max` cells, ending in `…` when it had to cut.
pub fn truncate(s: &str, max: usize) -> String {
    let s = s.lines().next().unwrap_or_default();
    if width(s) <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        w += cw;
        out.push(c);
    }
    out.push('…');
    out
}

/// Cuts a path to at most `max` cells in its middle, so its last name stays whole (`/private/tmp/cl…/gitrepo`), as
/// the apps cut a folder; a last name too long for `max` ends in `…` too.
pub fn truncate_path(path: &str, max: usize) -> String {
    let Some(cut) = path.rfind(['/', '\\']).filter(|&at| at > 0 && width(path) > max) else {
        return truncate(path, max);
    };
    let (lead, last) = path.split_at(cut);
    truncate(&format!("{}{last}", truncate(lead, max.saturating_sub(width(last)))), max)
}

/// Wraps styled text to `width` cells. Breaks after spaces when it can, anywhere
/// otherwise (so CJK text wraps between characters). `first` / `rest` prefix each line.
pub fn wrap(
    spans: &[Span<'static>],
    width: usize,
    first: &[Span<'static>],
    rest: &[Span<'static>],
) -> Vec<Line<'static>> {
    let cells: Vec<(char, Style)> =
        spans.iter().flat_map(|s| s.content.chars().map(move |c| (c, s.style))).filter(|(c, _)| *c != '\r').collect();
    let mut out = vec![];
    let mut i = 0;
    let mut is_first = true;
    loop {
        let prefix = if is_first { first } else { rest };
        let room = width.saturating_sub(prefix.iter().map(|s| self::width(&s.content)).sum()).max(1);
        let (mut end, mut w, mut brk) = (i, 0, None);
        while end < cells.len() {
            let c = cells[end].0;
            if c == '\n' {
                break;
            }
            let cw = c.width().unwrap_or(0);
            if w + cw > room {
                break;
            }
            w += cw;
            end += 1;
            if c == ' ' {
                brk = Some(end);
            }
        }
        if end == i && end < cells.len() && cells[end].0 != '\n' {
            end += 1; // a glyph wider than the room still has to go somewhere
        }
        let mut next = end;
        if end < cells.len() && !matches!(cells[end].0, '\n' | ' ') {
            if let Some(b) = brk.filter(|&b| b > i) {
                end = b;
                next = b;
            }
        } else if end < cells.len() && cells[end].0 == '\n' {
            next = end + 1; // skip the newline
        }
        let mut line: Vec<Span<'static>> = prefix.to_vec();
        let mut shown = end;
        while shown > i && cells[shown - 1].0 == ' ' && next != cells.len() {
            shown -= 1; // no trailing spaces at a soft break
        }
        push_cells(&mut line, &cells[i..shown]);
        out.push(Line::from(line));
        is_first = false;
        if next >= cells.len() {
            break;
        }
        i = next;
        // Leading spaces after a soft break are dropped.
        if cells[i - 1].0 != '\n' {
            while i < cells.len() && cells[i].0 == ' ' {
                i += 1;
            }
            if i >= cells.len() {
                break;
            }
        }
    }
    out
}

fn push_cells(line: &mut Vec<Span<'static>>, cells: &[(char, Style)]) {
    let mut run = String::new();
    let mut style = None;
    for &(c, s) in cells {
        if style != Some(s) && !run.is_empty() {
            line.push(Span::styled(std::mem::take(&mut run), style.unwrap_or_default()));
        }
        style = Some(s);
        run.push(c);
    }
    if !run.is_empty() {
        line.push(Span::styled(run, style.unwrap_or_default()));
    }
}

/// Whether a Markdown link opens anywhere (web or mail): a path on the computer opens nowhere (#779).
fn is_web_link(dest: &str) -> bool {
    ["http:", "https:", "mailto:"].iter().any(|p| dest.get(..p.len()).is_some_and(|head| head.eq_ignore_ascii_case(p)))
}

/// The punctuation prose never intends as part of a URL, however legal inside one (the GFM autolink rule).
const TRAILING_PUNCTUATION: [char; 10] = ['?', '!', '.', ',', ':', ';', '*', '_', '~', '\''];

/// How much of a greedily scanned bare URL is the URL itself, in chars: trailing punctuation and closing
/// brackets the URL doesn't open stay outside (`…/A_(b)` keeps its balanced final `)`). The same rule as
/// the desktop's `bareUrlLength` and iOS `MarkdownBareLinks`.
fn bare_url_len(scanned: &[char]) -> usize {
    let mut counts = bracket_counts(scanned);
    let mut end = scanned.len();
    loop {
        let before = end;
        while end > 0 && TRAILING_PUNCTUATION.contains(&scanned[end - 1]) {
            end -= 1;
        }
        while end > 0 && scanned[end - 1] == '>' {
            end -= 1;
        }
        for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
            while end > 0
                && scanned[end - 1] == close
                && counts.get(&close).copied().unwrap_or_default() > counts.get(&open).copied().unwrap_or_default()
            {
                if let Some(count) = counts.get_mut(&close) {
                    *count -= 1;
                }
                end -= 1;
            }
        }
        if end == before {
            return end;
        }
    }
}

fn bracket_counts(scanned: &[char]) -> HashMap<char, usize> {
    let mut counts = HashMap::new();
    for &c in scanned {
        if matches!(c, '(' | ')' | '[' | ']' | '{' | '}') {
            *counts.entry(c).or_insert(0) += 1;
        }
    }
    counts
}

/// The end (exclusive) of the usable bare `http(s)` URL starting at `start`: the scan ends at whitespace,
/// `<`, a backtick or a quote, and the host starts with a letter, digit or `[` (IPv6).
fn scan_bare_link(chars: &[char], start: usize) -> Option<usize> {
    let matches = |scheme: &str| {
        chars.len() >= start + scheme.len()
            && scheme.chars().enumerate().all(|(i, c)| chars[start + i].to_ascii_lowercase() == c)
    };
    let scheme = if matches("https://") {
        8
    } else if matches("http://") {
        7
    } else {
        return None;
    };
    // Only a glued ASCII letter or digit keeps it plain (`xhttps://…` is a word, not a URL); glued CJK or
    // punctuation links, as Android's autolink library treats them — CJK prose doesn't space before a URL.
    if start > 0 && chars[start - 1].is_ascii_alphanumeric() {
        return None;
    }
    let mut end = start + scheme;
    while end < chars.len() && !chars[end].is_whitespace() && !['<', '`', '"'].contains(&chars[end]) {
        end += 1;
    }
    if end == start + scheme {
        return None;
    }
    let host = chars[start + scheme];
    if !(host.is_alphanumeric() || host == '[') {
        return None;
    }
    let len = bare_url_len(&chars[start..end]);
    (len > scheme).then_some(start + len)
}

/// Inline Markdown: `code`, **bold**, *italic* / _italic_, [text](url).
pub fn inline(text: &str, base: Style) -> Vec<Span<'static>> {
    let t = theme();
    let mut out = vec![];
    let mut run = String::new();
    let (mut bold, mut italic) = (false, false);
    let style = |bold: bool, italic: bool| {
        let mut s = base;
        if bold {
            s = s.add_modifier(Modifier::BOLD);
        }
        if italic {
            s = s.add_modifier(Modifier::ITALIC);
        }
        s
    };
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let flush = |run: &mut String, out: &mut Vec<Span<'static>>, s: Style| {
        if !run.is_empty() {
            out.push(Span::styled(std::mem::take(run), s));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '`'
            && let Some(len) = chars[i + 1..].iter().position(|&x| x == '`')
        {
            flush(&mut run, &mut out, style(bold, italic));
            let code: String = chars[i + 1..i + 1 + len].iter().collect();
            out.push(Span::styled(code, t.code));
            i += len + 2;
            continue;
        }
        if c == '*' && chars.get(i + 1) == Some(&'*') {
            flush(&mut run, &mut out, style(bold, italic));
            bold = !bold;
            i += 2;
            continue;
        }
        let word_edge = |j: usize| j == 0 || !chars[j - 1].is_alphanumeric();
        // A `*` closes italic only with no space just before it, so `*.js and *.ts` stay as they are.
        let star_closes = |j: usize| j > 0 && !chars[j - 1].is_whitespace();
        let closes_later = if c == '*' {
            (i + 1..chars.len()).any(|j| chars[j] == '*' && star_closes(j))
        } else {
            chars[i + 1..].contains(&c)
        };
        if (c == '*' || (c == '_' && word_edge(i)) || (c == '_' && italic))
            && (if italic { c != '*' || star_closes(i) } else { closes_later })
            && chars.get(i + 1).is_some_and(|n| !n.is_whitespace() || italic)
        {
            flush(&mut run, &mut out, style(bold, italic));
            italic = !italic;
            i += 1;
            continue;
        }
        if c == '['
            && let Some(close) = chars[i..].iter().position(|&x| x == ']').map(|p| p + i)
            && chars.get(close + 1) == Some(&'(')
            && let Some(end) = chars[close..].iter().position(|&x| x == ')').map(|p| p + close)
        {
            flush(&mut run, &mut out, style(bold, italic));
            let label: String = chars[i + 1..close].iter().collect();
            let dest: String = chars[close + 2..end].iter().collect();
            let s = style(bold, italic);
            out.push(Span::styled(label, if is_web_link(&dest) { s.add_modifier(Modifier::UNDERLINED) } else { s }));
            i = end + 1;
            continue;
        }
        // A bare `http(s)` URL underlines like a Markdown link (the terminals that detect URLs open them);
        // its trimmed trailing punctuation is ordinary text, scanned again from the URL's end.
        if (c == 'h' || c == 'H')
            && let Some(end) = scan_bare_link(&chars, i)
        {
            flush(&mut run, &mut out, style(bold, italic));
            let url: String = chars[i..end].iter().collect();
            out.push(Span::styled(url, style(bold, italic).add_modifier(Modifier::UNDERLINED)));
            i = end;
            continue;
        }
        run.push(c);
        i += 1;
    }
    flush(&mut run, &mut out, style(bold, italic));
    out
}

/// Block Markdown to wrapped lines: headings, lists, quotes, fenced code, rules.
pub fn render(text: &str, width: usize, indent: usize) -> Vec<Line<'static>> {
    let t = theme();
    let pad = Span::raw(" ".repeat(indent));
    let mut out = vec![];
    let mut in_code = false;
    for raw in text.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            let code = raw.replace('\t', "    ");
            let room = width.saturating_sub(indent + 2).max(1);
            let body = if self::width(&code) > room { truncate(&code, room) } else { code };
            let fill = room.saturating_sub(self::width(&body));
            out.push(Line::from(vec![
                pad.clone(),
                Span::styled(format!(" {body}{} ", " ".repeat(fill)), t.code_block),
            ]));
            continue;
        }
        if trimmed.is_empty() {
            out.push(Line::default());
            continue;
        }
        if let Some(h) = trimmed.strip_prefix('#') {
            let h = h.trim_start_matches('#').trim();
            out.extend(wrap(
                &inline(h, t.text.add_modifier(Modifier::BOLD)),
                width,
                std::slice::from_ref(&pad),
                std::slice::from_ref(&pad),
            ));
            continue;
        }
        if matches!(trimmed, "---" | "***" | "___") {
            out.push(Line::from(vec![
                pad.clone(),
                Span::styled("─".repeat(width.saturating_sub(indent).min(40)), t.line),
            ]));
            continue;
        }
        if let Some(q) = trimmed.strip_prefix('>') {
            let bar = Span::styled("▎ ", t.dim);
            out.extend(wrap(&inline(q.trim(), t.secondary), width, &[pad.clone(), bar.clone()], &[pad.clone(), bar]));
            continue;
        }
        let lead = raw.len() - trimmed.len();
        let nest = " ".repeat(lead.min(8));
        let bullet = ["- ", "* ", "+ "].iter().find_map(|b| trimmed.strip_prefix(b).map(|r| ("• ".to_owned(), r)));
        let numbered = || {
            let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
            (digits > 0 && trimmed[digits..].starts_with(". "))
                .then(|| (format!("{} ", &trimmed[..=digits]), &trimmed[digits + 2..]))
        };
        if let Some((mark, body)) = bullet.or_else(numbered) {
            let hang = " ".repeat(self::width(&mark));
            let first = [pad.clone(), Span::raw(nest.clone()), Span::styled(mark, t.secondary)];
            let rest = [pad.clone(), Span::raw(nest), Span::raw(hang)];
            out.extend(wrap(&inline(body, t.text), width, &first, &rest));
            continue;
        }
        out.extend(wrap(&inline(trimmed, t.text), width, std::slice::from_ref(&pad), std::slice::from_ref(&pad)));
    }
    while out.last().is_some_and(|l| l.spans.iter().all(|s| s.content.trim().is_empty())) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    #[test]
    fn wraps_at_spaces_and_between_cjk() {
        let l = wrap(&[Span::raw("hello brave new world")], 11, &[], &[]);
        assert_eq!(text(&l), ["hello brave", "new world"]);
        let l = wrap(&[Span::raw("你好世界再見")], 5, &[], &[]);
        assert_eq!(text(&l), ["你好", "世界", "再見"]);
    }

    #[test]
    fn keeps_hard_newlines_and_prefixes() {
        let l = wrap(&[Span::raw("a\nb")], 10, &[Span::raw("> ")], &[Span::raw("  ")]);
        assert_eq!(text(&l), ["> a", "  b"]);
    }

    #[test]
    fn inline_code_and_bold() {
        let s = inline("run `cargo` **now**", Style::default());
        let parts: Vec<&str> = s.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(parts, ["run ", "cargo", " ", "now"]);
    }

    #[test]
    fn a_star_after_a_space_is_no_italic() {
        let parts = |text| inline(text, Style::default()).iter().map(|s| s.content.to_string()).collect::<Vec<_>>();
        assert_eq!(parts("*.js and *.ts"), ["*.js and *.ts"]);
        assert_eq!(parts("an *italic* word"), ["an ", "italic", " word"]);
    }

    #[test]
    fn only_web_and_mail_links_are_underlined() {
        let s =
            inline("[web](HTTPS://codync.dev) [mail](mailto:a@b.c) [report](/Users/me/report.md)", Style::default());
        let underlined: Vec<&str> = s
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::UNDERLINED))
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(underlined, ["web", "mail"]);
        assert!(s.iter().any(|s| s.content == "report"));
    }

    fn underlined(source: &str) -> Vec<String> {
        inline(source, Style::default())
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::UNDERLINED))
            .map(|s| s.content.to_string())
            .collect()
    }

    #[test]
    fn bare_web_urls_underline_like_markdown_links() {
        assert_eq!(underlined("see https://codync.dev/docs end"), ["https://codync.dev/docs"]);
        assert_eq!(underlined("http://localhost:3000/a?b=1&c=2#d"), ["http://localhost:3000/a?b=1&c=2#d"]);
        assert_eq!(
            underlined("https://a.dev and HTTPS://b.dev/x"),
            ["https://a.dev", "HTTPS://b.dev/x"],
            "several in one message, either case"
        );
    }

    #[test]
    fn a_bare_url_leaves_its_trailing_punctuation_out() {
        assert_eq!(underlined("see https://a.dev/x."), ["https://a.dev/x"]);
        assert_eq!(underlined("(https://a.dev/x)"), ["https://a.dev/x"]);
        assert_eq!(underlined("https://a.dev/x)!"), ["https://a.dev/x"]);
        assert_eq!(
            underlined("https://en.wikipedia.org/wiki/A_(b)"),
            ["https://en.wikipedia.org/wiki/A_(b)"],
            "balanced parens keep"
        );
        assert_eq!(underlined("https://en.wikipedia.org/wiki/A_(b))"), ["https://en.wikipedia.org/wiki/A_(b)"]);
        let s = inline("see https://a.dev/x. next", Style::default());
        assert_eq!(s.iter().map(|s| s.content.as_ref()).collect::<Vec<_>>(), ["see ", "https://a.dev/x", ". next"]);
    }

    #[test]
    fn a_long_suffix_of_closing_brackets_trims_without_recounting_it() {
        let suffix = ")".repeat(5_000);
        let scanned: Vec<char> = format!("https://a.dev/{suffix}").chars().collect();
        assert_eq!(bare_url_len(&scanned), "https://a.dev/".chars().count());
    }

    #[test]
    fn no_bare_link_in_code_or_inside_a_word() {
        assert_eq!(underlined("`https://a.dev`"), Vec::<String>::new(), "a code span stays code");
        assert_eq!(underlined("xhttps://a.dev"), Vec::<String>::new());
        assert_eq!(underlined("1https://a.dev"), Vec::<String>::new());
        assert_eq!(underlined("见https://a.dev"), ["https://a.dev"], "glued CJK links: its prose has no spaces");
        assert_eq!(
            underlined("ftp://a.dev javascript:alert(1) file:///etc/passwd"),
            Vec::<String>::new(),
            "other schemes never scan"
        );
        assert_eq!(
            underlined("https:// then https://. then https://a.dev"),
            ["https://a.dev"],
            "a hostless one isn't one"
        );
    }

    #[test]
    fn a_bare_url_inside_emphasis_or_a_link_label_stays_sane() {
        assert_eq!(underlined("**https://a.dev**"), ["https://a.dev"], "bold around it still shows");
        assert_eq!(
            underlined("[https://a.dev](https://b.dev)"),
            ["https://a.dev"],
            "a Markdown link is one span, not nested"
        );
        let s = inline("[docs](https://b.dev) https://a.dev", Style::default());
        let u: Vec<&str> = s
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::UNDERLINED))
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(u, ["docs", "https://a.dev"]);
    }

    #[test]
    fn truncates_by_width() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("你好世界", 5), "你好…");
        assert_eq!(truncate("ok", 5), "ok");
    }

    #[test]
    fn a_path_is_cut_in_the_middle_keeping_its_last_name() {
        assert_eq!(truncate_path("/private/tmp/claude-501/gitrepo", 20), "/private/tm…/gitrepo");
        assert_eq!(truncate_path(r"C:\Users\me\code\app", 12), r"C:\User…\app");
        assert_eq!(truncate_path("~/code/app", 20), "~/code/app");
        assert_eq!(truncate_path("/a/a-very-long-last-name", 10), "…/a-very-…");
        assert_eq!(truncate_path("no-separator-at-all", 8), "no-sepa…");
    }
}
