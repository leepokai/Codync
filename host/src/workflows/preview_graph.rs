//! A disposable layout. The saved graph still contains only the user's triggers.
use super::{Branch, Graph, NodeKind, edge, node};
use serde_json::{Map, Value};

type Inputs = Vec<(String, Option<Branch>)>;

pub(in crate::workflows) fn layout(source: &Graph, rows: &[Value]) -> Graph {
    let mut graph = Graph { nodes: vec![], edges: vec![], strokes: vec![] };
    let mut inputs = vec![];
    for trigger in source.nodes.iter().filter(|n| n.kind == NodeKind::Trigger) {
        let mut trigger = trigger.clone();
        trigger.at.x = 0.;
        trigger.at.y = inputs.len() as f64 * 300.;
        inputs.push((trigger.id.clone(), None));
        graph.nodes.push(trigger);
    }
    let mut layout = Layout { graph, rows, cursor: 0 };
    layout.path(0, inputs, 1, 0);
    layout.graph
}

struct Layout<'a> {
    graph: Graph,
    rows: &'a [Value],
    cursor: usize,
}

impl Layout<'_> {
    // Sibling arms start at the same column. Only nonterminal exits join the continuation.
    fn path(&mut self, depth: u64, mut inputs: Inputs, mut column: usize, lane: usize) -> (Inputs, usize, usize) {
        let mut bottom = lane;
        while let Some(row) = self.rows.get(self.cursor) {
            let tag = row["kind"].as_str().unwrap_or("runtime");
            if row["depth"] != depth || tag == "else" {
                break;
            }
            self.cursor += 1;
            let kind = match tag {
                "agent" | "workflow" => NodeKind::Agent,
                "approval" => NodeKind::Approval,
                "if" | "catch" => NodeKind::Condition,
                "return" | "stop" | "output" => NodeKind::Output,
                _ => NodeKind::Prompt,
            };
            let mut id = format!("preview-{}", self.cursor);
            while self.graph.nodes.iter().any(|n| n.id == id) {
                id.push('_');
            }
            let fields = Map::from_iter([
                ("previewKind".into(), tag.into()),
                ("label".into(), row["label"].clone()),
                ("sourceLine".into(), row["line"].clone()),
            ]);
            self.graph.nodes.push(node(id.clone(), kind, column as f64 * 380., lane as f64 * 320., fields));
            column += 1;
            for (from, branch) in inputs.drain(..) {
                self.graph.edges.push(edge(&from, &id, branch));
            }
            if kind == NodeKind::Condition {
                let (yes, end, last) = self.path(depth + 1, vec![(id.clone(), Some(Branch::Yes))], column, lane + 1);
                inputs.extend(yes);
                bottom = bottom.max(last);
                let no = vec![(id, Some(Branch::No))];
                if self.rows.get(self.cursor).is_some_and(|r| r["depth"] == depth && r["kind"] == "else") {
                    self.cursor += 1;
                    let (other, x, y) = self.path(depth + 1, no, column, last + 1);
                    inputs.extend(other);
                    column = x;
                    bottom = bottom.max(y);
                } else {
                    inputs.extend(no);
                }
                column = column.max(end);
            } else if !matches!(tag, "return" | "stop") {
                inputs.push((id, None));
            }
        }
        (inputs, column, bottom)
    }
}
