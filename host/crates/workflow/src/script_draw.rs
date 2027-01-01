//! The steps and lines a script draws on the canvas. A script whose order no lines can say isn't drawn: it runs as it
//! is written.

use super::parse::{key_text, string_lit, text};
use super::{edge, field_map, json_str, node, order_edge, side_edge, triggers_only};
use crate::graph::loop_edges;
use crate::model::{Branch, Edge, Graph, NodeKind, Point, default_graph, field_str, new_id};
use boa_ast::StatementListItem;
use boa_ast::declaration::{Binding, Declaration, LexicalDeclaration};
use boa_ast::expression::Expression;
use boa_ast::expression::access::{PropertyAccess, PropertyAccessField, SimplePropertyAccess};
use boa_ast::expression::literal::PropertyDefinition;
use boa_ast::expression::operator::assign::{Assign, AssignOp, AssignTarget};
use boa_ast::expression::operator::binary::{ArithmeticOp, BinaryOp, RelationalOp};
use boa_ast::statement::{If, Statement};
use boa_interner::Interner;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Match a return against the approved canvas, never against the last agent to finish.
/// Canvas-generated scripts have node hints. A handwritten script draws nodes in source order.
pub fn returned_agents(known: fn(&str) -> bool, script: &str, graph: &Graph) -> Vec<String> {
    let Ok(super::parse::Kind::Static(steps)) = super::parse::inspect(known, script).map(|s| s.kind) else {
        return Vec::new();
    };
    let nodes: Vec<_> = graph.nodes.iter().filter(|n| n.kind != NodeKind::Trigger && !n.kind.is_annotation()).collect();
    steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.returned && s.kind == NodeKind::Agent)
        .filter_map(|(i, step)| {
            let node = match &step.hint {
                Some(id) => nodes.iter().copied().find(|n| &n.id == id)?,
                None => *nodes.get(i)?,
            };
            (node.kind == step.kind && node.fields == step.fields).then(|| node.id.clone())
        })
        .collect()
}

pub struct Step {
    /// The step's id on the canvas, from its `// @node` comment.
    hint: Option<String>,
    returned: bool,
    kind: NodeKind,
    fields: Map<String, Value>,
    inputs: Vec<Input>,
}

/// One line into a step. The steps before it are named by their place in the script.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    /// `args.input`, the text that started the run.
    Args,
    /// The run started. Its text isn't read.
    Start,
    /// The text of that step.
    Text(usize),
    /// That step finished. Its text isn't read.
    Wait(usize),
    /// That condition took this side. `text`: the step also reads what the condition tested.
    Side { condition: usize, branch: Branch, text: bool },
}

/// One text a step can read: the line that brings it, or one from each side of a condition, of which a run opens one.
/// A text no line brings is empty.
type Text = Vec<Input>;

/// What an expression gives a step: its own words, then the texts it reads.
struct Said {
    words: String,
    reads: Vec<Text>,
}

/// A text the step before hands on: what the script calls it, and the lines that bring it from there.
#[derive(Clone)]
struct Handed {
    reads: Vec<Text>,
    lines: Text,
}

/// What the next step of a block comes after.
#[derive(Clone, Copy)]
enum After {
    Start,
    Step(usize),
    /// A condition, on one of its sides.
    Side {
        condition: usize,
        branch: Branch,
    },
    /// Both sides of a condition, or a `return`. Only a text both sides hand on leads further.
    Sides,
}

/// A block of the script, as far as it is read.
#[derive(Clone)]
struct Block {
    names: BTreeMap<String, Vec<Text>>,
    /// The condition whose side this is.
    side: Option<usize>,
    after: After,
    handed: Vec<Handed>,
}

impl Block {
    /// The lines that bring `reads` from the step before, when it hands them on.
    fn handed_on(&self, reads: &[Text]) -> Option<&Text> {
        self.handed.iter().find(|handed| handed.reads == reads).map(|handed| &handed.lines)
    }

    /// Goes on after both sides of a condition. A name they gave a text holds what each side hands on.
    fn join(&mut self, yes: &Self, no: &Self) {
        (self.after, self.handed) = (After::Sides, Vec::new());
        for (name, texts) in &mut self.names {
            let (yes_texts, no_texts) = (&yes.names[name], &no.names[name]);
            if yes_texts == texts && no_texts == texts {
                continue;
            }
            let ends = yes.handed_on(yes_texts).zip(no.handed_on(no_texts));
            let lines = ends.map(|(yes, no)| [yes.as_slice(), no].concat());
            *texts = vec![lines.clone().unwrap_or_default()];
            self.handed.extend(lines.map(|lines| Handed { reads: texts.clone(), lines }));
        }
    }
}

struct Draw<'a> {
    interner: &'a Interner,
    hints: std::slice::Iter<'a, String>,
    steps: Vec<Step>,
}

/// The steps of a script's body, or nothing when the canvas can't draw it.
pub fn steps(body: &[StatementListItem], interner: &Interner, hints: &[String]) -> Option<Vec<Step>> {
    let mut draw = Draw { interner, hints: hints.iter(), steps: Vec::new() };
    let input = Handed { reads: vec![vec![Input::Args]], lines: vec![Input::Args] };
    let mut block = Block { names: BTreeMap::new(), side: None, after: After::Start, handed: vec![input] };
    draw.items(&mut block, body)?;
    Some(draw.steps)
}

/// How many of `steps` are calls in the script.
pub fn calls(steps: &[Step]) -> usize {
    steps.iter().filter(|step| matches!(step.kind, NodeKind::Agent | NodeKind::Approval | NodeKind::Output)).count()
}

impl Draw<'_> {
    fn items(&mut self, block: &mut Block, items: &[StatementListItem]) -> Option<()> {
        for item in items {
            let statement = match item {
                StatementListItem::Statement(statement) => statement.as_ref(),
                StatementListItem::Declaration(declaration) => {
                    let Declaration::Lexical(name) = declaration.as_ref() else { return None };
                    self.declare(block, name)?;
                    continue;
                }
            };
            match statement {
                Statement::Expression(Expression::Assign(assign)) => self.assign(block, assign)?,
                Statement::Expression(call) => {
                    self.call(block, call)?;
                }
                Statement::If(condition) => self.condition(block, condition)?,
                Statement::Return(returned) => {
                    match returned.target() {
                        Some(call @ Expression::Await(_)) => {
                            let at = self.call(block, call)?;
                            self.steps[at].returned = true;
                        }
                        Some(value) if string_lit(value, self.interner).as_deref() != Some("") => {
                            let reads = self.read(block, value)?;
                            let [lines] = reads.as_slice() else { return None };
                            for line in lines {
                                if let Input::Text(at) = *line {
                                    // A value computed before this branch would also exist on its other side.
                                    if block.side.is_some_and(|condition| at <= condition) {
                                        return None;
                                    }
                                    self.steps[at].returned = true;
                                }
                            }
                        }
                        _ => {}
                    }
                    (block.after, block.handed) = (After::Sides, Vec::new());
                    return Some(());
                }
                Statement::Empty => {}
                _ => return None,
            }
        }
        Some(())
    }

    /// A literal `const` is a prompt and an awaited call an agent. Anything else names texts from before.
    fn declare(&mut self, block: &mut Block, declared: &LexicalDeclaration) -> Option<()> {
        let [name] = declared.variable_list().as_ref() else { return None };
        let Binding::Identifier(id) = name.binding() else { return None };
        let texts = match name.init() {
            None => vec![Text::new()],
            Some(call @ Expression::Await(_)) => {
                let at = self.call(block, call)?;
                if self.steps[at].kind != NodeKind::Agent {
                    return None;
                }
                vec![vec![Input::Text(at)]]
            }
            Some(value) => match string_lit(value, self.interner).filter(|_| declared.is_const()) {
                Some(words) => {
                    let fields = field_map(&[("text", json_str(&words))]);
                    vec![vec![Input::Text(self.add(NodeKind::Prompt, fields, Vec::new()))]]
                }
                None => self.named(block, value)?,
            },
        };
        // A side that declares a name from outside it again would change the outer one here.
        block.names.insert(text(self.interner, id.sym()), texts).is_none().then_some(())
    }

    /// Only texts from before are assigned. A script that assigns a call isn't drawn.
    fn assign(&self, block: &mut Block, assign: &Assign) -> Option<()> {
        let AssignTarget::Identifier(id) = assign.lhs() else { return None };
        if assign.op() != AssignOp::Assign {
            return None;
        }
        let texts = self.named(block, assign.rhs())?;
        *block.names.get_mut(&text(self.interner, id.sym()))? = texts;
        Some(())
    }

    /// Adds the step of an awaited `agent`, `approval` or `output`.
    fn call(&mut self, block: &mut Block, call: &Expression) -> Option<usize> {
        let Expression::Await(wait) = call else { return None };
        let Expression::Call(call) = wait.target() else { return None };
        let Expression::Identifier(function) = call.function() else { return None };
        match (text(self.interner, function.sym()).as_str(), call.args()) {
            ("agent", [given, options]) if self.drawable_options(options) => {
                let bot = super::parse::agent_bot(options, self.interner).ok()?;
                let Said { words, reads } = self.said(block, given)?;
                let fields = field_map(&[("botId", json_str(&bot)), ("task", json_str(&words))]);
                self.record(block, NodeKind::Agent, fields, reads)
            }
            ("approval", [question]) => {
                let fields = field_map(&[("question", json_str(&string_lit(question, self.interner)?))]);
                // It hands on what it is given once approved.
                let given = block.handed.first().map(|handed| handed.reads.clone()).unwrap_or_default();
                self.record(block, NodeKind::Approval, fields, given)
            }
            ("output", [options]) => {
                let (fields, reads) = self.output(block, options)?;
                self.record(block, NodeKind::Output, fields, reads)
            }
            _ => None,
        }
    }

    fn drawable_options(&self, options: &Expression) -> bool {
        let Expression::ObjectLiteral(options) = options else { return false };
        // Graph steps always fail the run. An optional agent must stay in JavaScript.
        let mut required = false;
        for property in options.properties() {
            let PropertyDefinition::Property(key, value) = property else { return false };
            match key_text(key, self.interner) {
                Some("bot" | "label") => {}
                Some("required") => {
                    required = super::parse::literal_json(value, self.interner) == Some(Value::Bool(true));
                }
                _ => return false,
            }
        }
        required
    }

    fn output(&self, block: &Block, options: &Expression) -> Option<(Map<String, Value>, Vec<Text>)> {
        let Expression::ObjectLiteral(options) = options else { return None };
        let mut fields = Map::new();
        let mut reads = None;
        for option in options.properties() {
            let PropertyDefinition::Property(key, value) = option else { return None };
            let key = key_text(key, self.interner)?;
            match key {
                "text" => reads = Some(self.named(block, value)?),
                "target" | "bot" => {
                    let key = if key == "bot" { "botId" } else { key };
                    fields.insert(key.to_owned(), json_str(&string_lit(value, self.interner)?));
                }
                _ => return None,
            }
        }
        matches!(field_str(&fields, "target")?, "notify" | "chat").then_some((fields, reads?))
    }

    /// The texts `value` names. It has no words of its own.
    fn named(&self, block: &Block, value: &Expression) -> Option<Vec<Text>> {
        self.said(block, value).filter(|said| said.words.is_empty()).map(|said| said.reads)
    }

    /// Reads a sum the way a step is given its input: its own words, then one text, or several as `Input 1:` and on.
    /// An empty line ends the words. A sum without it is read only as `"words" + text`, as it always was.
    fn said(&self, block: &Block, sum: &Expression) -> Option<Said> {
        let mut parts = Vec::new();
        flatten(sum, &mut parts);
        let pair = parts.len() == 2;
        // The words before each name, and those after the last one.
        let mut words = vec![String::new()];
        let mut named = Vec::new();
        for part in parts {
            if let Some(literal) = string_lit(part, self.interner) {
                words.last_mut()?.push_str(&literal);
            } else {
                named.push(self.read(block, part)?);
                words.push(String::new());
            }
        }
        let last = words.pop()?;
        let Some((own, between)) = words.split_first() else { return Some(Said { words: last, reads: Vec::new() }) };
        let own: &str = match named.as_slice() {
            [_] => own,
            [_, input] if *input == [[Input::Args]] && words.iter().all(String::is_empty) => own,
            _ => {
                if !(2..).zip(between).all(|(number, words)| *words == format!("\n\nInput {number}:\n")) {
                    return None;
                }
                own.strip_suffix("Input 1:\n")?
            }
        };
        if !last.is_empty() || (named.len() > 1 && named.iter().any(|texts| texts.len() != 1)) {
            return None;
        }
        let own = match own.strip_suffix("\n\n") {
            Some(own) => own,
            None if own.is_empty() || pair => own,
            None => return None,
        };
        Some(Said { words: own.to_owned(), reads: named.concat() })
    }

    /// The texts `part` names.
    fn read(&self, block: &Block, part: &Expression) -> Option<Vec<Text>> {
        match part {
            Expression::PropertyAccess(PropertyAccess::Simple(access)) => {
                let Expression::Identifier(id) = access.target() else { return None };
                (text(self.interner, id.sym()) == "args" && self.is_field(access, "input"))
                    .then(|| vec![vec![Input::Args]])
            }
            Expression::Identifier(id) => block.names.get(&text(self.interner, id.sym())).cloned(),
            _ => None,
        }
    }

    fn is_field(&self, access: &SimplePropertyAccess, name: &str) -> bool {
        matches!(access.field(), PropertyAccessField::Const(field) if text(self.interner, field.sym()) == name)
    }

    /// Adds a condition and the steps on both its sides.
    fn condition(&mut self, block: &mut Block, stmt: &If) -> Option<()> {
        let (op, value, tested) = self.test(stmt.cond())?;
        let reads = self.named(block, tested)?;
        let fields = field_map(&[("op", json_str(op)), ("value", json_str(&value))]);
        let condition = self.record(block, NodeKind::Condition, fields, reads.clone())?;
        let side = |branch| Block {
            side: Some(condition),
            after: After::Side { condition, branch },
            handed: vec![Handed { reads: reads.clone(), lines: vec![Input::Side { condition, branch, text: true }] }],
            ..block.clone()
        };
        let (mut yes, mut no) = (side(Branch::Yes), side(Branch::No));
        let Statement::Block(body) = stmt.body() else { return None };
        self.items(&mut yes, body.statement_list().statements())?;
        match stmt.else_node() {
            None => {}
            Some(Statement::Block(body)) => self.items(&mut no, body.statement_list().statements())?,
            Some(Statement::If(inner)) => self.condition(&mut no, inner)?,
            Some(_) => return None,
        }
        block.join(&yes, &no);
        Some(())
    }

    /// The operation of a condition, what it looks for and what it tests.
    fn test<'e>(&self, test: &'e Expression) -> Option<(&'static str, String, &'e Expression)> {
        match test {
            Expression::Call(call) => match (call.function(), call.args()) {
                (Expression::Identifier(id), [tested, value]) if text(self.interner, id.sym()) == "match" => {
                    Some(("regex", string_lit(value, self.interner)?, tested))
                }
                (Expression::PropertyAccess(PropertyAccess::Simple(access)), [value])
                    if self.is_field(access, "includes") =>
                {
                    Some(("contains", string_lit(value, self.interner)?, access.target()))
                }
                _ => None,
            },
            Expression::Binary(binary) if binary.op() == BinaryOp::Relational(RelationalOp::StrictEqual) => {
                let value = string_lit(binary.rhs(), self.interner)?;
                match self.trimmed(binary.lhs()) {
                    Some(tested) if value.is_empty() => Some(("empty", value, tested)),
                    _ => Some(("equals", value, binary.lhs())),
                }
            }
            _ => None,
        }
    }

    /// `x` in `x.trim()`.
    fn trimmed<'e>(&self, expr: &'e Expression) -> Option<&'e Expression> {
        let Expression::Call(call) = expr else { return None };
        let Expression::PropertyAccess(PropertyAccess::Simple(access)) = call.function() else { return None };
        (call.args().is_empty() && self.is_field(access, "trim")).then(|| access.target())
    }

    /// Adds a step that reads these texts, with the lines that make it run where the script does, or nothing when no
    /// lines can.
    fn record(
        &mut self,
        block: &mut Block,
        kind: NodeKind,
        fields: Map<String, Value>,
        reads: Vec<Text>,
    ) -> Option<usize> {
        let handed = block.handed_on(&reads);
        let mut inputs = handed.cloned().unwrap_or_else(|| reads.concat());
        match block.after {
            // A schedule or a webhook starts only what its trigger leads to.
            After::Start if !inputs.contains(&Input::Args) => inputs.push(Input::Start),
            After::Step(last) if !inputs.contains(&Input::Text(last)) => inputs.push(Input::Wait(last)),
            After::Side { condition, branch } if handed.is_none() => {
                inputs.push(Input::Side { condition, branch, text: false });
            }
            After::Sides if !block.handed.iter().any(|handed| reads.contains(&handed.lines)) => return None,
            _ => {}
        }
        let stays = block.side.is_none_or(|side| self.stays_on(side, &inputs));
        if reads.contains(&Text::new()) || !stays || !self.fit(&inputs) {
            return None;
        }
        let at = self.add(kind, fields, inputs);
        let own = |reads| vec![Handed { reads, lines: vec![Input::Text(at)] }];
        match kind {
            NodeKind::Condition => return Some(at),
            NodeKind::Agent => block.handed = own(vec![vec![Input::Text(at)]]),
            NodeKind::Approval => block.handed = if reads.is_empty() { Vec::new() } else { own(reads) },
            // It hands nothing on, so the step before it still does, but a condition has one line on each side.
            _ if matches!(block.after, After::Side { .. }) => block.handed.clear(),
            _ => {}
        }
        block.after = After::Step(at);
        Some(at)
    }

    /// Whether a step with these lines only runs on this side of the condition `side`. Any text starts a step, so
    /// either a line it has to wait for comes from there, or every line does.
    fn stays_on(&self, side: usize, inputs: &[Input]) -> bool {
        let inside = |input: &Input| match *input {
            Input::Args | Input::Start => false,
            // A prompt has its text whichever side is taken.
            Input::Text(at) | Input::Wait(at) => at > side && self.steps[at].kind != NodeKind::Prompt,
            Input::Side { condition, .. } => condition >= side,
        };
        let waits = |input: &Input| matches!(input, Input::Wait(_) | Input::Side { text: false, .. });
        inputs.iter().all(inside) || inputs.iter().any(|input| waits(input) && inside(input))
    }

    /// Whether these can be lines: one between two steps, and one on each side of a condition.
    fn fit(&self, inputs: &[Input]) -> bool {
        let side = |input: &Input| match *input {
            Input::Side { condition, branch, .. } => Some((condition, branch)),
            _ => None,
        };
        inputs.iter().enumerate().all(|(at, input)| {
            let mut lines = self.steps.iter().flat_map(|step| &step.inputs).chain(&inputs[..at]);
            !inputs[..at].contains(input) && (side(input).is_none() || lines.all(|line| side(line) != side(input)))
        })
    }

    fn add(&mut self, kind: NodeKind, fields: Map<String, Value>, inputs: Vec<Input>) -> usize {
        self.steps.push(Step { returned: false, hint: self.hints.next().cloned(), kind, fields, inputs });
        self.steps.len() - 1
    }
}

fn flatten<'e>(sum: &'e Expression, parts: &mut Vec<&'e Expression>) {
    match sum {
        Expression::Binary(binary) if binary.op() == BinaryOp::Arithmetic(ArithmeticOp::Add) => {
            flatten(binary.lhs(), parts);
            flatten(binary.rhs(), parts);
        }
        Expression::Parenthesized(inner) => flatten(inner.expression(), parts),
        part => parts.push(part),
    }
}

/// The canvas of `steps`. One that was on `previous` keeps its id and place.
pub fn assemble(previous: &Graph, steps: &[Step]) -> Graph {
    let Graph { mut nodes, mut edges, strokes } = triggers_only(previous);
    if !nodes.iter().any(|n| n.kind == NodeKind::Trigger) {
        nodes.splice(0..0, default_graph().nodes);
    }
    let triggers: Vec<String> = nodes.iter().filter(|n| n.kind == NodeKind::Trigger).map(|n| n.id.clone()).collect();
    let mut ids: Vec<String> = Vec::new();
    let mut x = 80.0;
    for step in steps {
        let old = previous.nodes.iter().find(|n| step.hint.as_ref() == Some(&n.id) && n.kind == step.kind);
        let (id, at) = old.map_or_else(
            || {
                x += 400.0;
                (new_id(), Point { x, y: 80.0 })
            },
            |node| (node.id.clone(), node.at),
        );
        for input in &step.inputs {
            match *input {
                Input::Args => edges.extend(triggers.iter().map(|trigger| edge(trigger, &id, None))),
                Input::Start => edges.extend(triggers.iter().map(|trigger| order_edge(trigger, &id))),
                Input::Text(at) => edges.push(edge(&ids[at], &id, None)),
                Input::Wait(at) => edges.push(order_edge(&ids[at], &id)),
                Input::Side { condition, branch, text } => edges.push(side_edge(&ids[condition], &id, branch, text)),
            }
        }
        nodes.push(node(id.clone(), step.kind, at.x, at.y, step.fields.clone()));
        ids.push(id);
    }
    // A script has no words for a line back to an earlier step, so one stays unless its side leads somewhere else now.
    let back = loop_edges(previous);
    let place = |id: &String| ids.iter().position(|step| step == id);
    for line in previous.edges.iter().filter(|line| back.contains(&line.id)) {
        let taken = |edge: &Edge| edge.branch.is_some() && (&edge.from, edge.branch) == (&line.from, line.branch);
        if place(&line.to).is_some() && place(&line.from) > place(&line.to) && !edges.iter().any(taken) {
            edges.push(line.clone());
        }
    }
    Graph { nodes, edges, strokes }
}
