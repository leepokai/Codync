//! The script face of a workflow: generate one from the canvas, or accept one a bot wrote.

#[path = "script_draw.rs"]
mod draw;
pub use draw::returned_agents;
#[path = "script_format.rs"]
pub mod format;
#[path = "script_parse.rs"]
mod parse;
#[path = "script_preview.rs"]
mod preview;
#[path = "preview_graph.rs"]
mod preview_graph;
pub use preview_graph::layout as preview_layout;
#[path = "script_upgrade.rs"]
pub mod upgrade;

use super::graph::{BotState, loop_edges};
use super::limits::MAX_TITLE;
use super::model::{Branch, Edge, Graph, Node, NodeKind, Point, PortType, field_str};
use super::outline::{outline_of, reading_order};
use anyhow::Result;
use parse::Kind;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fmt::Write as _;

pub use parse::{Meta, presentation};

pub struct Applied {
    pub source: &'static str,
    pub script: String,
    pub graph: Graph,
    pub title: Option<String>,
    /// What this script takes off the canvas because the canvas can't draw it.
    pub left: Option<&'static str>,
}

pub fn has_body(graph: &Graph) -> bool {
    graph.nodes.iter().any(|n| {
        matches!(
            n.kind,
            NodeKind::Prompt | NodeKind::Agent | NodeKind::Condition | NodeKind::Approval | NodeKind::Output
        )
    })
}

/// A canvas save rewrites the script people and bots read. The walker still runs the graph.
pub fn generate(title: &str, graph: &Graph) -> String {
    let step = |id: &String| graph.nodes.iter().find(|node| node.id == *id && node.kind != NodeKind::Trigger);
    let steps: Vec<&Node> = reading_order(graph).iter().filter_map(step).collect();
    let outline = outline_of(graph).map(|list| {
        [list.main, list.condition.into_iter().collect(), list.yes, list.no, list.after, list.loose].concat()
    });
    let mut draft = Draft::new(graph);
    let mut left = outline.map_or_else(|| steps.clone(), |ids| ids.iter().filter_map(step).collect());
    draft.block(&mut left);
    if !left.is_empty() {
        // Some step belongs to no block, such as one a line from before a condition leads to.
        draft = Draft::new(graph);
        draft.flat(&steps);
    }
    let is_output = |id: &str| steps.iter().any(|step| step.id == id && step.kind == NodeKind::Output);
    let returned = draft.known.iter().rfind(|known| !is_output(known.lines[0].0));
    let returned = returned.map_or("args.input", |known| known.name.as_str()).to_owned();
    draft.line(&format!("return {returned}"));
    let body = draft.lines.join("\n");
    format!(
        "export const meta = {{\n  name: {},\n  description: \"\"\n}}\n\n{body}\n",
        js_str(&title.chars().take(MAX_TITLE).collect::<String>())
    )
}

/// The script of a canvas as it is stored, or a new one. Until 2.65 the host wrote one without what a condition and an
/// approval hand on, without a condition no outline has, and without the task of a step with several inputs, so a save
/// of that script would take them off the canvas.
pub fn current(known: fn(&str) -> bool, title: &str, graph: &Graph, stored: &str) -> String {
    // What the steps are given: a text on each line and a task.
    let given = |graph: &Graph| {
        let tasks = graph.nodes.iter().filter(|node| !field_str(&node.fields, "task").unwrap_or("").is_empty());
        graph.edges.iter().filter(|edge| !edge.is_order()).count() + tasks.count()
    };
    // Of the scripts that were drawn, only the host's own had a `let`, for its condition. Others had just the `if`.
    let by_host = stored.contains("\n  let ");
    let stale = match parse::check(known, stored, &|_| BotState::Ok).map(|checked| checked.kind) {
        Ok(Kind::Static(steps)) => {
            (by_host || !stored.contains("if (")) && given(&draw::assemble(graph, &steps)) < given(graph)
        }
        _ => by_host,
    };
    if stale { generate(title, graph) } else { stored.to_owned() }
}

pub fn script_title(script: &str) -> Option<String> {
    parse::meta_name(script)
}

/// Whether the canvas can draw `script`: its steps are fixed, not decided while it runs.
pub fn draws(known: fn(&str) -> bool, script: &str) -> Result<bool> {
    Ok(matches!(parse::check(known, script, &|_| BotState::Ok)?.kind, Kind::Static(_)))
}

pub fn children(known: fn(&str) -> bool, script: &str) -> Result<std::collections::BTreeSet<String>> {
    Ok(parse::inspect(known, script)?.children)
}

pub fn requests(known: fn(&str) -> bool, script: &str) -> Result<Vec<crate::request::Request>> {
    Ok(parse::inspect(known, script)?.agents)
}

pub fn agent_ids(known: fn(&str) -> bool, script: &str) -> Result<Vec<String>> {
    let requests = requests(known, script)?;
    for request in &requests {
        request.check(known)?;
    }
    Ok(requests.into_iter().filter_map(|r| r.bot).collect())
}

pub fn prepare(
    known: fn(&str) -> bool,
    script: &str,
    previous: &Graph,
    previous_script: &str,
    bots: &impl Fn(&str) -> BotState,
) -> Result<Applied> {
    let checked = parse::check(known, script, bots)?;
    let title = title_change(&checked.meta, previous_script);
    let (source, graph, left) = match &checked.kind {
        Kind::Static(steps) => ("graph", draw::assemble(previous, steps), None),
        Kind::Dynamic => ("script", triggers_only(previous), body_of(previous)),
    };
    Ok(Applied { source, script: script.to_owned(), graph, title, left })
}

/// What a canvas with steps loses when a script it can't draw replaces it.
fn body_of(graph: &Graph) -> Option<&'static str> {
    let conditions = graph.nodes.iter().any(|node| node.kind == NodeKind::Condition);
    has_body(graph).then_some(if conditions { "condition_left_canvas" } else { "left_canvas" })
}

fn title_change(meta: &Meta, previous_script: &str) -> Option<String> {
    if previous_script.is_empty() {
        return Some(meta.name.clone());
    }
    match parse::meta_name(previous_script) {
        Some(old) if old != meta.name => Some(meta.name.clone()),
        _ => None,
    }
}

pub fn triggers_only(previous: &Graph) -> Graph {
    Graph {
        nodes: previous
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Trigger || n.kind.is_annotation())
            .cloned()
            .collect(),
        edges: Vec::new(),
        strokes: previous.strokes.clone(),
    }
}

/// Where a line comes from: a step, or a side of a condition.
type Source<'a> = (&'a str, Option<Branch>);

/// What the script calls the text some lines bring.
struct Known<'a> {
    /// One line, or, after a condition, one from each of its sides, of which a run opens one.
    lines: Vec<Source<'a>>,
    /// Empty for an output, which has no text.
    name: String,
    /// The depth of the block it belongs to. Every run has what belongs to the outermost, 1.
    depth: usize,
}

/// A canvas as it is written down.
struct Draft<'a> {
    graph: &'a Graph,
    loops: HashSet<String>,
    lines: Vec<String>,
    depth: usize,
    names: u32,
    /// What the next line can name.
    known: Vec<Known<'a>>,
}

impl<'a> Draft<'a> {
    fn new(graph: &'a Graph) -> Self {
        let mut draft =
            Self { graph, loops: loop_edges(graph), lines: Vec::new(), depth: 1, names: 0, known: Vec::new() };
        for trigger in graph.nodes.iter().filter(|node| node.kind == NodeKind::Trigger) {
            draft.know(trigger, None, "args.input".into());
        }
        draft
    }

    /// Writes the steps of `left` that run exactly when this block does, conditions after the others.
    fn block(&mut self, left: &mut Vec<&'a Node>) {
        loop {
            let ready = |conditions: bool| {
                let mut steps = (0..left.len()).filter(|at| (left[*at].kind == NodeKind::Condition) == conditions);
                steps.find_map(|at| Some((at, self.given_here(left[at])?)))
            };
            let Some((at, reads)) = ready(false).or_else(|| ready(true)) else { return };
            let node = left.remove(at);
            self.line(&format!("// @node {}", node.id));
            if node.kind == NodeKind::Condition {
                self.condition(node, &reads, left);
            } else {
                let name = self.step(node, &reads);
                self.know(node, None, name);
            }
        }
    }

    /// What `node` is given if it runs exactly when this block does: each line into it is open here, and one it can't
    /// start without belongs to this block.
    fn given_here(&self, node: &Node) -> Option<Vec<String>> {
        let (waits, texts) = self.lines_into(node);
        let mut here = self.depth == 1;
        for wait in waits {
            here |= self.known.iter().find(|known| known.lines == [wait])?.depth == self.depth;
        }
        let mut reads = Vec::new();
        let mut all_here = !texts.is_empty();
        let mut texts = texts.as_slice();
        while let Some(text) = texts.first() {
            let known = self.known.iter().find(|known| !known.name.is_empty() && known.lines.contains(text))?;
            let (lines, rest) = texts.split_at_checked(known.lines.len())?;
            if !lines.iter().all(|line| known.lines.contains(line)) {
                return None;
            }
            all_here &= known.depth == self.depth;
            reads.push(known.name.clone());
            texts = rest;
        }
        (here || all_here).then_some(reads)
    }

    /// The lines into `node` that it only waits for, and those that bring it a text.
    fn lines_into(&self, node: &Node) -> (Vec<Source<'a>>, Vec<Source<'a>>) {
        let (mut waits, mut texts) = (Vec::new(), Vec::new());
        let mut started = false;
        for edge in self.graph.edges.iter().filter(|edge| edge.to == node.id && !self.loops.contains(&edge.id)) {
            let from_trigger = self.graph.nodes.iter().any(|n| n.id == edge.from && n.kind == NodeKind::Trigger);
            if edge.is_order() {
                waits.push((edge.from.as_str(), edge.branch));
            } else if !from_trigger || !started {
                // One trigger starts a run, whichever it is, so its text comes once.
                started |= from_trigger;
                texts.push((edge.from.as_str(), edge.branch));
            }
        }
        (waits, texts)
    }

    /// Writes a condition with the steps on its sides. The text of the side that ran gets a name for the steps after.
    fn condition(&mut self, node: &'a Node, reads: &[String], left: &mut Vec<&'a Node>) {
        let tested = sum("", reads);
        let result = self.name();
        self.line(&format!("let {result};"));
        let mut ends = Vec::new();
        for (open, side) in [(format!("if ({}) {{", test(node, &tested)), Branch::Yes), ("} else {".into(), Branch::No)]
        {
            self.line(&open);
            self.depth += 1;
            let outside = self.known.len();
            self.know(node, Some(side), tested.clone());
            self.block(left);
            let mut inside = self.known.split_off(outside).into_iter();
            let end = inside.rfind(|known| !known.name.is_empty()).expect("the first is what the condition tested");
            self.line(&format!("{result} = {};", end.name));
            ends.extend(end.lines);
            self.depth -= 1;
        }
        self.line("}");
        self.known.push(Known { lines: ends, name: result, depth: self.depth });
    }

    /// Writes each step on its own, after those that lead to it, to run when the lines into it bring something. Any
    /// canvas can be written like this, but the script isn't drawn again.
    fn flat(&mut self, steps: &[&'a Node]) {
        self.line("const given = (...texts) => {");
        self.line("  const came = texts.filter((text) => text !== null);");
        self.line("  if (came.length < 2) return came[0] ?? null;");
        self.line(r#"  return came.map((text, at) => "Input " + (at + 1) + ":\n" + text).join("\n\n");"#);
        self.line("};");
        for &node in steps {
            let (waits, texts) = self.lines_into(node);
            let known = |line: &Source<'a>| self.known.iter().find(|known| known.lines == [*line]);
            // It is null in a run that doesn't have it.
            let maybe = |line: &&Source<'a>| known(line).is_some_and(|known| known.depth > 1);
            let name = |line: &Source<'a>| known(line).map(|known| known.name.clone());
            let mut needs: Vec<String> = waits.iter().filter(maybe).filter_map(name).collect();
            let mut reads: Vec<String> = texts.iter().filter_map(name).collect();
            let may_miss = texts.iter().filter(maybe).count();
            self.line(&format!("// @node {}", node.id));
            if may_miss > 0 {
                let given = self.name();
                self.line(&format!("const {given} = given({});", reads.join(", ")));
                needs.extend((may_miss == texts.len()).then(|| given.clone()));
                reads = vec![given];
            }
            let mut when: Vec<String> = needs.iter().map(|name| format!("{name} !== null")).collect();
            if node.kind == NodeKind::Condition {
                let tested = sum("", &reads);
                when.push(test(node, &tested));
                for side in [Branch::Yes, Branch::No] {
                    let name = self.name();
                    self.line(&format!("const {name} = {} ? {tested} : null;", when.join(" && ")));
                    when.pop();
                    when.push(format!("{name} === null"));
                    self.known.push(Known { lines: vec![(node.id.as_str(), Some(side))], name, depth: 2 });
                }
            } else if when.is_empty() {
                let name = self.step(node, &reads);
                self.know(node, None, name);
            } else {
                let name = self.name();
                self.line(&format!("let {name} = null;"));
                self.line(&format!("if ({}) {{", when.join(" && ")));
                self.depth += 1;
                let text = self.step(node, &reads);
                self.line(&format!("{name} = {};", if text.is_empty() { "\"\"" } else { &text }));
                self.know(node, None, name);
                self.depth -= 1;
                self.line("}");
            }
        }
    }

    /// Writes the call of a step, and gives what the script calls its text: nothing for an output.
    fn step(&mut self, node: &Node, reads: &[String]) -> String {
        let field = |key: &str| field_str(&node.fields, key).unwrap_or("");
        match node.kind {
            NodeKind::Prompt => self.named(&js_str(field("text"))),
            NodeKind::Agent => {
                let (bot, task) = (js_str(field("botId")), field("task"));
                let label = js_str(&label_of(task));
                self.named(&format!(
                    "await agent({}, {{ bot: {bot}, required: true, label: {label} }})",
                    sum(task, reads)
                ))
            }
            NodeKind::Approval => {
                let question = field("question");
                let question = if question.is_empty() { "Approve this step?" } else { question };
                self.line(&format!("await approval({})", js_str(question)));
                // Approved, it hands on what it was given.
                let given = sum("", reads);
                if reads.len() < 2 { given } else { self.named(&given) }
            }
            NodeKind::Output => {
                let to = match field("target") {
                    "chat" => format!("target: \"chat\", bot: {}", js_str(field("botId"))),
                    _ => "target: \"notify\"".into(),
                };
                self.line(&format!("await output({{ {to}, text: {} }})", sum("", reads)));
                String::new()
            }
            _ => String::new(),
        }
    }

    fn named(&mut self, value: &str) -> String {
        let name = self.name();
        self.line(&format!("const {name} = {value}"));
        name
    }

    fn name(&mut self) -> String {
        self.names += 1;
        format!("step{}", self.names)
    }

    fn know(&mut self, node: &'a Node, side: Option<Branch>, name: String) {
        self.known.push(Known { lines: vec![(node.id.as_str(), side)], name, depth: self.depth });
    }

    fn line(&mut self, line: &str) {
        self.lines.push(format!("{}{line}", "  ".repeat(self.depth)));
    }
}

/// What a condition asks about the text it tests.
fn test(node: &Node, tested: &str) -> String {
    let probe = if tested.contains(" + ") { format!("({tested})") } else { tested.to_owned() };
    let value = js_str(field_str(&node.fields, "value").unwrap_or(""));
    match field_str(&node.fields, "op").unwrap_or("contains") {
        "equals" => format!("{probe} === {value}"),
        "empty" => format!("{probe}.trim() === \"\""),
        "regex" => format!("match({probe}, {value})"),
        _ => format!("{probe}.includes({value})"),
    }
}

/// A step's own words and the texts it is given, as a run puts them together: one as it is, several numbered.
fn sum(words: &str, texts: &[String]) -> String {
    let own = if words.is_empty() { String::new() } else { format!("{words}\n\n") };
    match texts {
        [] => js_str(words),
        [text] if words.is_empty() => text.clone(),
        [text] => format!("{} + {text}", js_str(&own)),
        _ => {
            let numbered = texts.iter().enumerate().map(|(at, text)| {
                let before = if at == 0 { own.as_str() } else { "\n\n" };
                format!("{} + {text}", js_str(&format!("{before}Input {}:\n", at + 1)))
            });
            numbered.collect::<Vec<_>>().join(" + ")
        }
    }
}

fn label_of(task: &str) -> String {
    let line = task.lines().next().unwrap_or("").trim();
    let line = if line.is_empty() { "Agent" } else { line };
    line.chars().take(80).collect()
}

fn js_str(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub fn node(id: String, kind: NodeKind, x: f64, y: f64, fields: Map<String, Value>) -> Node {
    Node { id, kind, at: Point { x, y }, size: None, locked: false, fields, schedule: None }
}

fn line(from: &str, to: &str, branch: Option<Branch>, carries: &str) -> Edge {
    // Both sides of a condition can lead into one step.
    let side = branch.map_or_else(String::new, |branch| format!(".{}", branch.as_str()));
    Edge {
        id: format!("{from}{side}>{to}:{carries}"),
        from: from.to_owned(),
        to: to.to_owned(),
        port: PortType::Text,
        branch,
    }
}

pub fn edge(from: &str, to: &str, branch: Option<Branch>) -> Edge {
    line(from, to, branch, "text")
}

/// The later step waits for the earlier one. The line carries no text.
pub fn order_edge(from: &str, to: &str) -> Edge {
    line(from, to, None, "order")
}

/// The step runs on that side of the condition, given the text it tested or only waiting for it.
fn side_edge(condition: &str, to: &str, side: Branch, text: bool) -> Edge {
    line(condition, to, Some(side), if text { "text" } else { "order" })
}

pub fn field_map(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
}

pub fn json_str(text: &str) -> Value {
    json!(text)
}

/// The crate's network and filesystem resolvers are disabled in Cargo.toml.
/// Bound pattern backtracking even when validation runs outside the script realm.
pub fn validator(schema: &Value) -> Result<jsonschema::Validator> {
    jsonschema::options()
        .with_pattern_options(jsonschema::PatternOptions::fancy_regex().backtrack_limit(10_000))
        .build(schema)
        .map_err(|_| anyhow::anyhow!("this step's schema isn't supported"))
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    use super::{Applied, BotState, Graph, Node, NodeKind, field_map, json, node, prepare};
    use crate::walk::fixtures::lines;
    /// A script that runs `statements`.
    pub fn body(statements: &str) -> String {
        format!("export const meta = {{ name: \"N\", description: \"\" }}\n{statements}\n  return \"\"\n")
    }

    /// What a save of `script` over `canvas` stores: always a graph the host takes.
    pub fn saved_over(script: &str, canvas: &Graph) -> Applied {
        let applied = prepare(|_| true, script, canvas, "", &|_| BotState::Ok).expect("valid fixture script");
        crate::graph::validate(&applied.graph, &|_| BotState::Ok).expect("valid fixture graph");
        applied
    }

    /// What a new workflow stores for a script that runs `statements`.
    pub fn saved(statements: &str) -> Applied {
        saved_over(&body(statements), &crate::model::default_graph())
    }

    /// Canvases a script can draw, as `canvas` reads them.
    pub const DRAWN: [&str; 13] = [
        "t>a a>c c.yes>b b>o c.no>q",
        "t>c c.yes>o c.no>q",
        "t>a u>a a>c c.yes>b c.no>n",
        // Both sides lead into one step, from a step of theirs or straight from the condition.
        "t>a a>c c.yes>b c.no>n b>o n>o",
        "t>a a>c c.yes>b b>x c.no>x",
        "t>a a>c c.yes>x c.no>x",
        "t>a a>c c.yes>d d.yes>b d.no>n",
        "t>a a>c m>c c.yes>b",
        // An approval before the condition, on a side and after both.
        "t>a a>p p>c c.yes>b c.no>o",
        "t>a a>c c.yes>b b>p p>x c.no>x",
        "t>a a>c c.yes>b b>p c.no>p p>x",
        // `b` also reads `s`, and only on the Yes side.
        "t>s s>a:order t>a a>c c.yes>b:order a>b s>b c.no>o",
        // Either trigger starts `a`, which reads neither.
        "t>a:order u>a:order a>c c.yes>b c.no>o",
    ];

    /// Canvases no script draws, because a line from outside a side starts a step whichever side is taken.
    pub const NOT_DRAWN: [&str; 5] = [
        "t>a a>c a>o c.yes>b b>o",
        "t>a t>s a>c c.yes>b b>o s>o",
        "t>a a>c c.yes>b m>b",
        "t>a a>c a>d c.yes>o d.yes>o",
        // No trigger leads to `o`, which an outline lists before the condition.
        "a>o t>b c.yes>o a>c",
    ];

    /// The canvas with these lines (see `walk::fixtures::lines`). A step's id says what it is.
    pub fn canvas(written: &str) -> Graph {
        let edges = lines(written);
        let mut nodes: Vec<Node> = Vec::new();
        for id in edges.iter().flat_map(|edge| [&edge.from, &edge.to]) {
            if nodes.iter().any(|node| node.id == *id) {
                continue;
            }
            let (kind, fields) = match id.as_str() {
                "t" | "u" => (NodeKind::Trigger, field_map(&[("trigger", json!("manual"))])),
                // interface-text-ok: test input shared with the host script snapshots.
                "m" => (NodeKind::Prompt, field_map(&[("text", json!("Be brief."))])),
                "c" => (NodeKind::Condition, field_map(&[("op", json!("contains")), ("value", json!("ship"))])),
                "d" => (NodeKind::Condition, field_map(&[("op", json!("contains")), ("value", json!("now"))])),
                "p" => (NodeKind::Approval, field_map(&[("question", json!("Ship?"))])),
                "o" | "q" => (NodeKind::Output, field_map(&[("target", json!("notify"))])),
                // interface-text-ok: test input shared with the host script snapshots.
                bot => (NodeKind::Agent, field_map(&[("botId", json!(bot)), ("task", json!("Do it."))])),
            };
            let x = nodes.last().map_or(80.0, |last| last.at.x + 400.0);
            nodes.push(node(id.clone(), kind, x, 80.0, fields));
        }
        Graph { nodes, edges, strokes: Vec::new() }
    }
}
#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use crate::model::Point;
    use crate::walk::fixtures::calls;
    use std::collections::BTreeSet;

    fn manual(id: &str) -> Node {
        node(id.into(), NodeKind::Trigger, 80.0, 80.0, field_map(&[("trigger", json!("manual"))]))
    }

    #[test]
    fn a_generated_chain_compiles_back_to_the_same_nodes() {
        let trigger = manual("t1");
        let agent = node(
            "a1".into(),
            NodeKind::Agent,
            480.0,
            80.0,
            field_map(&[("botId", json!("bot_abc")), ("task", json!("Review this."))]),
        );
        let output = node("o1".into(), NodeKind::Output, 880.0, 80.0, field_map(&[("target", json!("notify"))]));
        let graph = Graph {
            nodes: vec![trigger, agent, output],
            edges: vec![edge("t1", "a1", None), edge("a1", "o1", None)],
            strokes: Vec::new(),
        };
        let script = generate("Review", &graph);
        assert!(script.contains("// @node a1"), "{script}");
        assert!(!script.contains("|| \"\""), "{script}");
        let applied = prepare(|_| true, &script, &graph, "", &|_| BotState::Ok).unwrap();
        assert_eq!(applied.source, "graph");
        let trigger = applied.graph.nodes.iter().find(|n| n.kind == NodeKind::Trigger).unwrap();
        assert_eq!(trigger.id, "t1");
        assert_eq!(trigger.at, Point { x: 80.0, y: 80.0 });
        let agent = applied.graph.nodes.iter().find(|n| n.id == "a1").unwrap();
        assert_eq!(field_str(&agent.fields, "task"), Some("Review this."));
        assert_eq!(field_str(&agent.fields, "botId"), Some("bot_abc"));
        assert!(applied.graph.edges.iter().any(|e| e.from == "t1" && e.to == "a1"));
        assert!(applied.graph.edges.iter().any(|e| e.from == "a1" && e.to == "o1"));
    }

    #[test]
    fn an_approval_waits_without_copying_its_text() {
        let script = "export const meta = { name: \"Ship\", description: \"\" }\n  const a = await agent(\"Review\", { bot: \"bot\", required: true, label: \"Review\" })\n  const b = await agent(\"Sum up\", { bot: \"bot\", required: true })\n  await approval(\"Ship?\")\n  await output({ target: \"notify\", text: a })\n  return \"\"\n";
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        let applied = prepare(|_| true, script, &graph, "", &|_| BotState::Ok).unwrap();
        let output = applied.graph.nodes.iter().find(|node| node.kind == NodeKind::Output).unwrap();
        let approval = applied.graph.nodes.iter().find(|node| node.kind == NodeKind::Approval).unwrap();
        let into_output: Vec<_> = applied.graph.edges.iter().filter(|edge| edge.to == output.id).collect();
        assert!(into_output.iter().any(|edge| edge.from == approval.id && edge.id.ends_with(":order")));
        assert!(into_output.iter().all(|edge| edge.id.ends_with(":order") || edge.from != approval.id));
    }

    #[test]
    fn bot_references_must_be_direct_and_unambiguous() {
        for source in [
            "const run = agent; return run('test', {bot:'a'});",
            "return agent('test', {bot:'a', bot:'b'});",
            "return agent('test', {bot:args.input});",
        ] {
            assert!(agent_ids(|_| true, &body(source)).is_err());
        }
    }

    #[test]
    fn awaited_calls_keep_their_order() {
        let script = "export const meta = { name: \"N\", description: \"\" }\n  const a = await agent(\"first\", { bot: \"a\", required: true });\n  const b = await agent(\"second\", { bot: \"b\", required: true });\n  await output({ target: \"chat\", bot: \"a\", text: a });\n  return \"\"\n";
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        let applied = prepare(|_| true, script, &graph, "", &|_| BotState::Ok).unwrap();
        let agent = |bot: &str| {
            applied
                .graph
                .nodes
                .iter()
                .find(|node| node.kind == NodeKind::Agent && field_str(&node.fields, "botId") == Some(bot))
                .unwrap()
                .id
                .clone()
        };
        let first = agent("a");
        let second = agent("b");
        let output = applied.graph.nodes.iter().find(|node| node.kind == NodeKind::Output).unwrap();
        let edges = &applied.graph.edges;
        assert!(edges.iter().any(|edge| edge.from == first && edge.to == second && edge.id.ends_with(":order")));
        assert!(edges.iter().any(|edge| edge.from == second && edge.to == output.id && edge.id.ends_with(":order")));
        assert!(edges.iter().any(|edge| edge.from == first && edge.to == output.id && !edge.id.ends_with(":order")));
    }

    #[test]
    fn an_order_edge_is_not_copied_into_the_next_prompt() {
        let first = node(
            "a".into(),
            NodeKind::Agent,
            80.0,
            200.0,
            field_map(&[("botId", json!("a")), ("task", json!("first"))]),
        );
        let second = node(
            "b".into(),
            NodeKind::Agent,
            80.0,
            320.0,
            field_map(&[("botId", json!("b")), ("task", json!("second"))]),
        );
        let graph =
            Graph { nodes: vec![manual("t"), first, second], edges: vec![order_edge("a", "b")], strokes: Vec::new() };
        let script = generate("N", &graph);
        assert!(script.contains("await agent(\"second\", { bot: \"b\","), "{script}");
    }

    #[test]
    fn every_call_that_reads_the_trigger_receives_it() {
        let script = "export const meta = { name: \"N\", description: \"\" }\n  const a = await agent(args.input, { bot: \"a\", required: true });\n  const b = await agent(args.input, { bot: \"b\", required: true });\n  return \"\"\n";
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        let applied = prepare(|_| true, script, &graph, "", &|_| BotState::Ok).unwrap();
        let trigger = applied.graph.nodes.iter().find(|node| node.kind == NodeKind::Trigger).unwrap();
        let agents: Vec<_> = applied.graph.nodes.iter().filter(|node| node.kind == NodeKind::Agent).collect();
        assert_eq!(agents.len(), 2);
        for agent in agents {
            assert!(
                applied
                    .graph
                    .edges
                    .iter()
                    .any(|edge| { edge.from == trigger.id && edge.to == agent.id && !edge.id.ends_with(":order") }),
                "{:?}",
                applied.graph.edges
            );
        }
    }

    #[test]
    fn one_output_can_follow_another() {
        let script = "export const meta = { name: \"N\", description: \"\" }\n  const a = await agent(\"first\", { bot: \"a\", required: true });\n  await output({ target: \"notify\", text: a });\n  await output({ target: \"notify\", text: a });\n  return \"\"\n";
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        let applied = prepare(|_| true, script, &graph, "", &|_| BotState::Ok).unwrap();
        crate::graph::validate(&applied.graph, &|_| BotState::Ok).expect("valid fixture graph");
        let outputs: Vec<_> = applied.graph.nodes.iter().filter(|node| node.kind == NodeKind::Output).collect();
        assert_eq!(outputs.len(), 2);
        assert!(
            applied
                .graph
                .edges
                .iter()
                .any(|edge| { edge.from == outputs[0].id && edge.to == outputs[1].id && edge.id.ends_with(":order") })
        );
    }

    #[test]
    fn a_condition_side_holds_several_steps() {
        let applied = saved(
            r#"
  const a = await agent(args.input, { bot: "a", required: true });
  if (match(a, "ship")) {
    const reply = await agent("Fix it.\n\n" + a, { bot: "b", required: true });
    await output({ target: "notify", text: reply });
  } else {
    const reply = await agent("Say no.", { bot: "n", required: true });
    await output({ target: "notify", text: reply });
  }"#,
        );
        assert_eq!(applied.source, "graph");
        assert_eq!(calls(&applied.graph, "ship it"), ["a: go", "b: Fix it.\n\nship it", "notify: from b"]);
        assert_eq!(calls(&applied.graph, "hold"), ["a: go", "n: Say no.", "notify: from n"]);
    }

    #[test]
    fn a_step_on_a_side_that_reads_an_earlier_step_runs_only_on_that_side() {
        for (side, made) in [
            (r#"await output({ target: "notify", text: s });"#, vec!["notify: from s"]),
            (
                r#"const b = await agent(a, { bot: "b", required: true }); await output({ target: "notify", text: s });"#,
                vec!["b: ship it", "notify: from s"],
            ),
            (
                r#"const b = await agent(a, { bot: "b", required: true }); await approval("Send it?"); await output({ target: "notify", text: "Input 1:\n" + b + "\n\nInput 2:\n" + s });"#,
                vec!["b: ship it", "approval: Send it?", "notify: Input 1:\nfrom b\n\nInput 2:\nfrom s"],
            ),
            (
                r#"const b = await agent(a, { bot: "b", required: true }); if (match(s, "from")) { await output({ target: "notify", text: s }); }"#,
                vec!["b: ship it", "notify: from s"],
            ),
        ] {
            let applied = saved(&format!(
                r#"
  const s = await agent("Sum up.", {{ bot: "s", required: true }});
  const a = await agent(args.input, {{ bot: "a", required: true }});
  if (match(a, "ship")) {{ {side} }} else {{ await output({{ target: "notify", text: a }}); }}"#
            ));
            assert_eq!(applied.source, "graph", "{side}");
            let first = ["s: Sum up.", "a: go"];
            assert_eq!(calls(&applied.graph, "ship it"), [first.as_slice(), &made].concat(), "{side}");
            assert_eq!(calls(&applied.graph, "hold"), ["s: Sum up.", "a: go", "notify: hold"], "{side}");
        }
    }

    #[test]
    fn a_condition_inside_a_side_keeps_its_own_sides() {
        let applied = saved(
            r#"
  const a = await agent(args.input, { bot: "a", required: true });
  if (match(a, "ship")) {
    if (match(a, "now")) {
      await output({ target: "notify", text: a });
    } else {
      const b = await agent(a, { bot: "b", required: true });
      await output({ target: "notify", text: b });
    }
  } else if (match(a, "hold")) {
    await approval("Hold?");
    await output({ target: "chat", bot: "a", text: a });
  }"#,
        );
        assert_eq!(applied.source, "graph");
        assert_eq!(calls(&applied.graph, "ship now"), ["a: go", "notify: ship now"]);
        assert_eq!(calls(&applied.graph, "ship later"), ["a: go", "b: ship later", "notify: from b"]);
        assert_eq!(calls(&applied.graph, "hold"), ["a: go", "approval: Hold?", "chat: hold"]);
        assert_eq!(calls(&applied.graph, "no"), ["a: go"]);
    }

    #[test]
    fn a_returned_call_is_a_step() {
        let applied = saved(
            r#"
  const a = await agent(args.input, { bot: "a", required: true });
  if (match(a, "ship")) { return await agent(a, { bot: "b", required: true }); }"#,
        );
        assert_eq!(applied.source, "graph");
        assert_eq!(calls(&applied.graph, "ship it"), ["a: go", "b: ship it"]);
        assert_eq!(calls(&applied.graph, "hold"), ["a: go"]);
    }

    #[test]
    fn a_step_the_lines_cannot_place_leaves_the_script_as_written() {
        for statements in [
            // Each text starts the step, so `s` would start the output on the No side as well.
            r#"const s = await agent("Sum up.", { bot: "s", required: true }); const a = await agent(args.input, { bot: "a", required: true }); if (match(a, "ship")) { const b = await agent(a, { bot: "b", required: true }); await output({ target: "notify", text: "Input 1:\n" + b + "\n\nInput 2:\n" + s }); }"#,
            // So would a prompt.
            r#"const a = await agent(args.input, { bot: "a", required: true }); if (match(a, "ship")) { const b = await agent(a, { bot: "b", required: true }); const m = "Be brief."; await agent("Input 1:\n" + b + "\n\nInput 2:\n" + m, { bot: "n", required: true }); }"#,
            // `b` runs on the side that doesn't return.
            r#"const a = await agent(args.input, { bot: "a", required: true }); if (match(a, "stop")) { return ""; } const b = await agent(a, { bot: "b", required: true });"#,
            // `b` runs after whichever side ran.
            r#"const a = await agent(args.input, { bot: "a", required: true }); if (match(a, "ship")) { await output({ target: "notify", text: a }); } const b = await agent(a, { bot: "b", required: true });"#,
            // Nothing on the No side hands `s` on.
            r#"const s = await agent("Sum up.", { bot: "s", required: true }); const a = await agent(args.input, { bot: "a", required: true }); let r; if (match(a, "ship")) { const b = await agent(a, { bot: "b", required: true }); r = b; } else { r = s; } await output({ target: "notify", text: r });"#,
            // The No side's one line goes to the first of the two.
            r#"const a = await agent(args.input, { bot: "a", required: true }); let r; if (match(a, "ship")) { const b = await agent(a, { bot: "b", required: true }); r = b; } else { r = a; } await output({ target: "notify", text: r }); await output({ target: "notify", text: r });"#,
            // An output on the canvas has no words of its own.
            r#"const a = await agent(args.input, { bot: "a", required: true }); await output({ target: "notify", text: "It said: " + a });"#,
            r#"const a = await agent(args.input, { bot: "a", required: true }); await output({ target: "notify", text: "Done." });"#,
            // A step is a call of its own.
            r#"let a; a = await agent(args.input, { bot: "a", required: true }); await output({ target: "notify", text: a });"#,
        ] {
            assert_eq!(saved(statements).source, "script", "{statements}");
        }
    }

    #[test]
    fn a_long_sum_is_drawn_only_when_an_empty_line_ends_its_words() {
        for (statements, source) in [
            (r#"await agent("Look." + "\n\n" + args.input, { bot: "a", required: true });"#, "graph"),
            (r#"await agent("Open docs/" + args.input, { bot: "a", required: true });"#, "graph"),
            (r#"await agent("Open " + ("docs/" + args.input), { bot: "a", required: true });"#, "script"),
            (
                r#"const s = await agent(args.input, { bot: "s", required: true }); await agent("Compare Input 1:\n" + s + "\n\nInput 2:\n" + args.input, { bot: "a", required: true });"#,
                "script",
            ),
        ] {
            assert_eq!(saved(statements).source, source, "{statements}");
        }
    }

    #[test]
    fn every_match_the_canvas_has_is_read_from_a_script() {
        for (test, op, value) in [
            (r#"a.includes("ship")"#, "contains", "ship"),
            (r#"a === "ship""#, "equals", "ship"),
            (r#"a.trim() === """#, "empty", ""),
            (r#"match(a, "ship")"#, "regex", "ship"),
            (r#"args.input.includes("ship")"#, "contains", "ship"),
        ] {
            let applied = saved(&format!(
                r#"
  const a = await agent(args.input, {{ bot: "a", required: true }});
  if ({test}) {{ await output({{ target: "notify", text: a }}); }}"#
            ));
            assert_eq!(applied.source, "graph", "{test}");
            let condition = applied.graph.nodes.iter().find(|n| n.kind == NodeKind::Condition).unwrap();
            assert_eq!(field_str(&condition.fields, "op"), Some(op), "{test}");
            assert_eq!(field_str(&condition.fields, "value"), Some(value), "{test}");
        }
    }

    fn line_ids(graph: &Graph) -> BTreeSet<String> {
        graph.edges.iter().map(|edge| edge.id.clone()).collect()
    }

    #[test]
    fn a_canvas_with_a_condition_keeps_its_steps_and_lines_through_a_script_save() {
        let matches = ["equals", "regex", "empty"].map(|op| (op, DRAWN[0]));
        for (op, written) in matches.into_iter().chain(DRAWN.map(|written| ("contains", written))) {
            let mut drawn = canvas(written);
            for condition in drawn.nodes.iter_mut().filter(|node| node.kind == NodeKind::Condition) {
                condition.fields.insert("op".into(), json!(op));
            }
            let script = generate("N", &drawn);
            let applied = saved_over(&script, &drawn);
            assert_eq!(applied.source, "graph", "{written}: {script}");
            assert_eq!(line_ids(&applied.graph), line_ids(&drawn), "{script}");
            for said in ["ship", "ship now", "hold", ""] {
                assert_eq!(calls(&applied.graph, said), calls(&drawn, said), "{written}, {said:?}: {script}");
            }
            assert_eq!(generate("N", &applied.graph), script, "{written}");
        }
    }

    #[test]
    fn a_line_back_to_an_earlier_step_stays_through_a_script_save() {
        let drawn = canvas("t>a a>c c.yes>o c.no>a");
        let script = generate("N", &drawn);
        assert_eq!(line_ids(&saved_over(&script, &drawn).graph), line_ids(&drawn), "{script}");
        let step = r#"await output({ target: "notify", text: step1 })"#;
        let led_on = script.replace("} else {", &format!("}} else {{ {step}"));
        let lines = line_ids(&saved_over(&led_on, &drawn).graph);
        assert!(lines.contains("c.yes>o:text") && !lines.contains("c.no>a:text"), "{lines:?}");
    }

    #[test]
    fn a_string_that_mentions_date_is_not_a_use_of_date() {
        let script = "export const meta = { name: \"Date note\", description: \"\" }\n\n  await output({ target: \"notify\", text: \"Date\" })\n  return \"\"\n";
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        assert!(prepare(|_| true, script, &graph, "", &|_| BotState::Ok).is_ok());
    }

    #[test]
    fn date_and_workflow_are_rejected() {
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        let date = "export const meta = { name: \"N\", description: \"\" }\n  return Date.now()\n";
        let err =
            prepare(|_| true, date, &graph, "", &|_| BotState::Ok).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(err.contains("Date"), "{err}");
        let nested = "export const meta = { name: \"N\", description: \"\" }\n  return workflow()\n";
        let err =
            prepare(|_| true, nested, &graph, "", &|_| BotState::Ok).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(err.contains("workflow"), "{err}");
    }

    #[test]
    fn eval_inside_a_for_loop_is_rejected() {
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        let script = "export const meta = { name: \"N\", description: \"\" }\n  for (;;) { eval(\"1\") }\n";
        let err =
            prepare(|_| true, script, &graph, "", &|_| BotState::Ok).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(err.contains("eval"), "{err}");
    }

    #[test]
    fn a_script_can_use_the_names_it_makes() {
        for statements in [
            r#"for (const word of ["x"]) { await agent(word, { bot: "a", required: true }); }"#,
            r#"for (const [at, word] of ["x"].entries()) { await agent(at + word, { bot: "a", required: true }); }"#,
            r#"for (const key in { x: 1 }) { await agent(key, { bot: "a", required: true }); }"#,
            r#"for (let i = 0, end = i + 2; i < end; i++) { await agent(String(i), { bot: "a", required: true }); }"#,
            r#"for (var i = 0; i < 2; i++) { await agent(String(i), { bot: "a", required: true }); } await agent(String(i), { bot: "a", required: true });"#,
            r#"try { await agent("Go.", { bot: "a", required: true }); } catch (e) { await agent(e.message, { bot: "a", required: true }); }"#,
            r#"const { title, by: [first] } = JSON.parse(args.input); await agent(title + first, { bot: "a", required: true });"#,
            r#"await Promise.all([{ word: "x" }].map(({ word }) => agent(word, { bot: "a", required: true })));"#,
        ] {
            assert_eq!(saved(statements).source, "script", "{statements}");
        }
    }

    #[test]
    fn a_loop_does_not_let_a_script_use_what_it_does_not_have() {
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        for (statements, name) in [
            (r#"for (const word of ["x"]) { await agent(words, { bot: "a", required: true }); }"#, "words"),
            (r#"for (word of ["x"]) { await agent(word, { bot: "a", required: true }); }"#, "word"),
            (r#"for (const Date of ["x"]) { await agent(Date, { bot: "a", required: true }); }"#, "Date"),
            (
                r#"try { await agent("Go.", { bot: "a", required: true }); } catch { await agent(e.message, { bot: "a", required: true }); }"#,
                "e",
            ),
        ] {
            let err = prepare(|_| true, &body(statements), &graph, "", &|_| BotState::Ok).err().map(|e| e.to_string());
            assert_eq!(err, Some(format!("This script uses \"{name}\", which isn't available")), "{statements}");
        }
    }

    #[test]
    fn a_deeply_nested_script_is_rejected() {
        let graph = Graph { nodes: vec![manual("t")], edges: Vec::new(), strokes: Vec::new() };
        let inner = format!("{}1{}", "[".repeat(80), "]".repeat(80));
        let script = format!("export const meta = {{ name: \"N\", description: \"\" }}\n  return {inner}\n");
        let err =
            prepare(|_| true, &script, &graph, "", &|_| BotState::Ok).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(err.contains("nested"), "{err}");
    }
}
