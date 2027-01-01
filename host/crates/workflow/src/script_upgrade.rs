//! Translate only direct calls. Edits use the original byte ranges, so literals and
//! comments that happen to contain old API names never get rewritten.
use super::format::{Part, parts, tokens};
use anyhow::{Context as _, Result, bail, ensure};
use std::ops::Range;

type Edit = (Range<usize>, String);

pub fn convert(known: fn(&str) -> bool, source: &str) -> Result<String> {
    let (_, body) = parts(source)?;
    let mut input = tokens(body);
    let Some(first) = input.next().transpose()? else { return Ok(source.into()) };
    if first.text != "export" {
        return Ok(source.into());
    }
    let items = std::iter::once(Ok(first)).chain(input).collect::<Result<Vec<_>>>()?;
    let words: Vec<_> = items.iter().map(|t| t.text).collect();
    ensure!(
        words.starts_with(&["export", "default", "async", "function", "(", "{"]),
        "line 1: unsupported workflow wrapper"
    );
    let signature =
        words.windows(3).position(|w| w == ["}", ")", "{"]).context("line 1: unsupported workflow parameters")?;
    ensure!(
        words[6..signature].iter().all(|p| matches!(
            *p,
            "," | "agent" | "args" | "approval" | "output" | "phase" | "log" | "pipeline" | "parallel"
        )),
        "line 1: renamed workflow parameter"
    );
    let end = items.len() - usize::from(words.last() == Some(&";"));
    let last = items[..end].last().context("line 1: missing workflow body")?;
    ensure!(last.text == "}", "line 1: unsupported code after workflow");
    let mut edits: Vec<Edit> = vec![
        (items[0].start..items[signature + 2].end, String::new()),
        (last.start..items[end..].first().map_or(last.end, |t| t.end), String::new()),
    ];
    let offset = source[..source.len() - body.len()].matches('\n').count();
    for (i, part) in items.iter().enumerate().skip(signature + 3) {
        if !matches!(part.text, "agent" | "output" | "pipeline") {
            continue;
        }
        let line = offset + part.line as usize;
        ensure!(words.get(i + 1) == Some(&"(") && words[i - 1] != ".", "line {line}: indirect {} reference", part.text);
        let args = arguments(&items, i + 1).with_context(|| format!("line {line}: unsupported arguments"))?;
        match part.text {
            "agent" => {
                ensure!((2..=3).contains(&args.len()) && args[0].len() == 1, "line {line}: computed bot id");
                let bot = &items[args[0].start];
                ensure!(bot.text.starts_with(['\'', '"']), "line {line}: computed bot id");
                edits.push((bot.start..bot.end, String::new()));
                let comma = &items[args[0].end];
                edits.push((comma.start..comma.end, String::new()));
                if let Some(options) = args.get(2) {
                    let open = &items[options.start];
                    ensure!(open.text == "{" && words[options.end - 1] == "}", "line {line}: computed options");
                    edits.push((open.end..open.end, format!(" bot: {}, required: true,", bot.text)));
                } else {
                    let end = items[args[1].end - 1].end;
                    edits.push((end..end, format!(", {{ bot: {}, required: true }}", bot.text)));
                }
            }
            "output" => {
                ensure!(args.len() == 1 && words[args[0].start] == "{", "line {line}: computed output options");
                for field in arguments(&items, args[0].start)? {
                    let key = &items[field.start];
                    ensure!(words.get(field.start + 1) == Some(&":"), "line {line}: indirect output field");
                    match key.text.trim_matches(['\'', '"']) {
                        "botId" => edits.push((key.start..key.end, "bot".into())),
                        "target" | "text" => {}
                        _ => bail!("line {line}: unknown output field"),
                    }
                }
            }
            _ => {
                for stage in args.iter().skip(1) {
                    let start = stage.start + usize::from(words[stage.start] == "async");
                    if words.get(start + 1) == Some(&"=>") {
                        continue;
                    }
                    ensure!(words.get(start) == Some(&"("), "line {line}: indirect pipeline stage");
                    let params = arguments(&items, start)?;
                    ensure!(
                        params.len() <= 2 && params.iter().all(|p| p.len() == 1),
                        "line {line}: complex pipeline parameters"
                    );
                    if let Some(index) = params.get(1) {
                        let pos = items[index.start].start;
                        let mut unused = "_item".to_owned();
                        while source.contains(&unused) {
                            unused.push('_');
                        }
                        edits.push((pos..pos, format!("{unused}, ")));
                    }
                }
            }
        }
    }
    edits.sort_unstable_by_key(|(span, _)| span.start);
    let mut converted = source[..source.len() - body.len()].to_owned();
    let mut start = 0;
    for (span, replacement) in edits {
        ensure!(start <= span.start, "line 1: overlapping edits");
        converted.push_str(&body[start..span.start]);
        converted.push_str(&replacement);
        start = span.end;
    }
    converted.push_str(&body[start..]);
    super::parse::check(known, &converted, &|_| crate::graph::BotState::Ok)
        .context("line 1: converted script needs review")?;
    Ok(converted)
}

fn arguments(items: &[Part<'_>], open: usize) -> Result<Vec<Range<usize>>> {
    let mut depth = 0;
    let mut start = open + 1;
    let mut args = Vec::new();
    for (i, item) in items.iter().enumerate().skip(start) {
        match item.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" | "," if depth == 0 => {
                if start < i {
                    args.push(start..i);
                }
                if item.text != "," {
                    return Ok(args);
                }
                start = i + 1;
            }
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
    }
    bail!("unclosed arguments")
}

#[cfg(test)]
mod tests {
    fn convert(source: &str) -> anyhow::Result<String> {
        super::convert(|_| true, source)
    }
    fn old(body: &str) -> String {
        format!(
            "export const meta = {{name:'T'}}\nexport default async function ({{ agent, output, pipeline }}) {{\n{body}\n}}"
        )
    }
    #[test]
    fn calls_change_without_touching_comments_or_strings() {
        let input = old(r#"// agent("old", "text")
const a = await agent("dev", "你好 🦀", {label:'A'});
await output({target:'chat',botId:'dev',text:a});
return pipeline([a], (v,i)=>i);"#);
        let new = convert(&input).unwrap();
        assert!(new.contains(r#"// agent("old", "text")"#));
        assert!(new.contains(r#"bot: "dev", required: true"#));
        assert!(new.contains("bot:'dev'"));
        assert!(new.contains("(v,_item, i)"));
        assert_eq!(new, convert(&new).unwrap());
    }
    #[test]
    fn a_semicolon_after_metadata_preserves_original_line_numbers() {
        let source = old("return agent(args.input,'x');").replace("}\nexport", "};\nexport");
        assert_eq!(convert(&source).unwrap_err().to_string(), "line 3: computed bot id");
        assert!(convert(&format!("{};", old("return 42;"))).unwrap().contains("return 42;"));
    }
    #[test]
    fn template_prompts_preserve_nested_expressions_and_literal_text() {
        let s = old("return agent('dev', `🦀 ${args.input}, ${`nested ${({x:1}).x}`} agent('x','y')`);");
        let new = convert(&s).unwrap();
        assert!(
            new.contains("`🦀 ${args.input}, ${`nested ${({x:1}).x}`} agent('x','y')`, { bot: 'dev', required: true }")
        );
        let nested = convert(&old("return `answer ${await agent('dev', args.input)}`;")).unwrap();
        assert!(nested.contains("bot: 'dev', required: true"));
    }
    #[test]
    fn aliases_and_computed_ids_are_reported_instead_of_guessed() {
        for body in ["const run=agent;return run('dev','x');", "return agent(args.input,'x');"] {
            assert!(convert(&old(body)).unwrap_err().to_string().contains("line 3"));
        }
    }
}
