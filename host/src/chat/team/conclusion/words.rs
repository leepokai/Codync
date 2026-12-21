//! The outward reply and a side's own report, before either is quoted or truncated.
use crate::prompt::Tag;

pub const EMPTY: &str = "未附對外回覆";

/// The protocol occupies a block of its own. Leave quoted, inline, indented and fenced examples alone.
pub fn split(text: &str) -> (String, Option<String>) {
    let (open, close) = (Tag::Conclusion.open(), Tag::Conclusion.close());
    let mut public = String::new();
    let mut private = Vec::new();
    let mut fence = None;
    let mut body = None::<String>;
    for line in text.split_inclusive('\n') {
        let start = line.trim_start_matches(' ');
        let indent = line.len() - start.len();
        let marker = start.chars().next().filter(|c| matches!(c, '`' | '~'));
        if let Some(c) = marker.filter(|_| indent < 4) {
            let n = start.chars().take_while(|ch| *ch == c).count();
            match fence {
                None if n >= 3 => fence = Some((c, n)),
                Some((m, len)) if m == c && n >= len && start[n..].trim().is_empty() => fence = None,
                _ => {}
            }
        }
        let mut part = line;
        if body.is_none()
            && fence.is_none()
            && indent < 4
            && let Some(rest) = start.strip_prefix(&open)
            && (!rest.contains(&close) || rest.trim_end().ends_with(&close))
        {
            part = rest;
            body = Some(String::new());
        }
        if let Some(block) = &mut body {
            if fence.is_none()
                && let Some(end) = part.trim_end().strip_suffix(&close)
            {
                block.push_str(end);
                private.push(block.trim_matches(['\n', '\r']).to_owned());
                body = None;
            } else {
                block.push_str(part);
            }
        } else {
            public.push_str(line);
        }
    }
    if let Some(rest) = body {
        private.push(rest);
    }
    if private.is_empty() {
        return (public, None);
    }
    (public.trim_end().to_owned(), Some(private.join("\n\n")))
}

pub fn outward(text: &str) -> String {
    let (answer, report) = split(text);
    if report.is_some() && answer.trim().is_empty() { EMPTY.into() } else { answer }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_answer_leaves_the_side() {
        let block = format!("{}private{}", Tag::Conclusion.open(), Tag::Conclusion.close());
        assert_eq!(outward(&block), EMPTY);
        assert_eq!(outward(&format!("answer\n{block}\n{block}")), "answer");
        for example in [
            format!("{block} is an example."),
            format!("Use {block}"),
            format!("`{block}`"),
            format!("    {block}"),
            format!("~~~xml\n{block}\n~~~"),
        ] {
            assert_eq!(outward(&example), example);
        }
    }
}
