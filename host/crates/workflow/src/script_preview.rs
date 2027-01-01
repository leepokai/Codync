//! A read-only view of possible calls. Never feed these rows to the runner or graph serializer.
use super::parse::{ALLOWED, key_text, string_lit, text};
use boa_ast::{
    Spanned, StatementListItem,
    declaration::{Binding, Declaration},
    expression::{Call, Expression, literal::PropertyDefinition},
    function::FormalParameterList,
    statement::Statement,
    visitor::{VisitWith, Visitor},
};
use boa_interner::{Interner, Sym, ToIndentedString};
use serde_json::{Value, json};
use std::{collections::HashMap, ops::ControlFlow, rc::Rc};

type Items<'a> = &'a [StatementListItem];
struct Helper<'a> {
    args: &'a FormalParameterList,
    body: Items<'a>,
    captured: Scope<'a>,
}

#[derive(Clone, Default)]
struct Scope<'a> {
    helpers: HashMap<Sym, Rc<Helper<'a>>>,
    labels: HashMap<Sym, String>,
    site: Option<i64>,
    caught: bool,
}

struct View<'a> {
    names: &'a Interner,
    shift: i64,
    rows: Vec<Value>,
    left: usize,
    nesting: usize,
}

pub(super) fn rows(body: Items<'_>, names: &Interner, shift: i64) -> Vec<Value> {
    let mut view = View { names, shift, rows: vec![], left: 8192, nesting: 0 };
    view.block(body, Scope::default(), 0);
    if view.left == 0 || view.rows.is_empty() {
        view.rows.push(json!({"kind":"runtime","depth":0}));
    }
    view.rows
}

impl<'a> View<'a> {
    fn visit(&mut self, depth: usize) -> bool {
        if self.nesting > 48 || depth > 16 || self.rows.len() >= 200 || self.left == 0 {
            self.left = 0;
            return false;
        }
        self.left -= 1;
        true
    }
    fn line(&self, expr: &Expression) -> i64 {
        i64::from(expr.span().start().line_number()) - self.shift
    }
    fn row(&mut self, kind: &str, label: &str, line: i64, depth: usize) {
        self.rows
            .push(json!({"kind":kind,"label":label.chars().take(120).collect::<String>(),"line":line,"depth":depth}));
    }
    fn block(&mut self, items: Items<'a>, mut scope: Scope<'a>, depth: usize) {
        for item in items {
            if !self.visit(depth) {
                return;
            }
            match item {
                StatementListItem::Declaration(d) => {
                    let Declaration::Lexical(lex) = d.as_ref() else { continue };
                    for var in lex.variable_list().as_ref() {
                        for name in boa_ast::operations::bound_names(var) {
                            scope.helpers.remove(&name);
                            scope.labels.remove(&name);
                        }
                        let Some(init) = var.init() else { continue };
                        let function = match init {
                            Expression::AsyncArrowFunction(f) => Some((f.parameters(), f.body().statements())),
                            Expression::ArrowFunction(f) => Some((f.parameters(), f.body().statements())),
                            _ => None,
                        };
                        if let (true, Binding::Identifier(id), Some((args, body))) =
                            (lex.is_const(), var.binding(), function)
                        {
                            if scope.helpers.len() < 128 {
                                let helper = Helper { args, body, captured: scope.clone() };
                                scope.helpers.insert(id.sym(), Rc::new(helper));
                            }
                        } else {
                            self.expr(init, &scope, depth);
                        }
                    }
                }
                StatementListItem::Statement(stmt) => {
                    self.stmt(stmt, &scope, depth);
                    if matches!(stmt.as_ref(), Statement::Return(_) | Statement::Throw(_)) {
                        break;
                    }
                }
            }
        }
    }
    fn stmt(&mut self, stmt: &'a Statement, scope: &Scope<'a>, depth: usize) {
        if !self.visit(depth) {
            return;
        }
        match stmt {
            Statement::Block(b) => self.block(b.statement_list().statements(), scope.clone(), depth),
            Statement::If(test) => {
                self.expr(test.cond(), scope, depth);
                let line = scope.site.unwrap_or_else(|| self.line(test.cond()));
                let at = self.rows.len();
                self.stmt(test.body(), scope, depth + 1);
                if self.rows.len() > at || test.else_node().is_some() {
                    let label = test.cond().to_indented_string(self.names, 0);
                    self.row("if", &label, line, depth);
                    self.rows[at..].rotate_right(1);
                }
                if let Some(other) = test.else_node() {
                    self.row("else", "", line, depth);
                    self.stmt(other, scope, depth + 1);
                }
            }
            Statement::Expression(e) => self.expr(e, scope, depth),
            Statement::Return(r) => {
                if let Some(e) = r.target() {
                    self.expr(e, scope, depth);
                }
                if scope.site.is_none() {
                    // A return value can throw before the handler or a finally block runs.
                    let kind = if scope.caught { "runtime" } else { "return" };
                    let line = r.target().map(|e| self.line(e));
                    self.rows.push(json!({"kind":kind,"line":line,"depth":depth}));
                }
            }
            Statement::Throw(t) => {
                self.expr(t.target(), scope, depth);
                if scope.caught {
                    // The handler can recover. Never sever the edge into it.
                    self.row("runtime", "", self.line(t.target()), depth);
                } else if scope.site.is_none() {
                    self.row("stop", "", self.line(t.target()), depth);
                }
            }
            Statement::Try(t) => {
                let handler = Scope { caught: scope.caught || t.finally().is_some(), ..scope.clone() };
                let body = Scope { caught: handler.caught || t.catch().is_some(), ..scope.clone() };
                self.block(t.block().statement_list().statements(), body, depth);
                if let Some(catch) = t.catch() {
                    let at = self.rows.len();
                    self.block(catch.block().statement_list().statements(), handler, depth + 1);
                    if self.rows.len() > at {
                        self.rows.insert(at, json!({"kind":"catch","depth":depth}));
                    }
                }
                if let Some(finally) = t.finally() {
                    self.block(finally.block().statement_list().statements(), scope.clone(), depth);
                }
            }
            Statement::Empty => {}
            _ => self.rows.push(json!({"kind":"runtime","depth":depth})),
        }
    }
    fn expr(&mut self, e: &'a Expression, scope: &Scope<'a>, depth: usize) {
        if !self.visit(depth) {
            return;
        }
        self.nesting += 1;
        match e {
            Expression::Unary(u) => self.expr(u.target(), scope, depth),
            Expression::Await(w) => self.expr(w.target(), scope, depth),
            Expression::Parenthesized(p) => self.expr(p.expression(), scope, depth),
            Expression::New(n) => self.call(n.call(), scope, depth),
            Expression::Call(c) => self.call(c, scope, depth),
            Expression::Assign(a) => self.expr(a.rhs(), scope, depth),
            Expression::ArrayLiteral(a) => {
                for e in a.as_ref().iter().flatten() {
                    self.expr(e, scope, depth);
                }
            }
            Expression::Binary(b) => {
                self.expr(b.lhs(), scope, depth);
                let op = b.op().to_string();
                if matches!(op.as_str(), "&&" | "||" | "??") {
                    let at = self.rows.len();
                    self.expr(b.rhs(), scope, depth + 1);
                    if self.rows.len() > at {
                        let lhs = b.lhs().to_indented_string(self.names, 0);
                        let label = match op.as_str() {
                            "&&" => lhs,
                            "||" => format!("!({lhs})"),
                            _ => format!("({lhs}) == null"),
                        };
                        self.row("if", &label, self.line(e), depth);
                        self.rows[at..].rotate_right(1);
                    }
                } else {
                    self.expr(b.rhs(), scope, depth);
                }
            }
            Expression::Conditional(c) => {
                self.expr(c.condition(), scope, depth);
                let at = self.rows.len();
                self.row("if", &c.condition().to_indented_string(self.names, 0), self.line(e), depth);
                self.expr(c.if_true(), scope, depth + 1);
                self.row("else", "", self.line(e), depth);
                self.expr(c.if_false(), scope, depth + 1);
                if self.rows.len() == at + 2 {
                    self.rows.truncate(at);
                }
            }
            Expression::ObjectLiteral(_)
            | Expression::PropertyAccess(_)
            | Expression::TemplateLiteral(_)
            | Expression::Spread(_) => {
                let _ = e.visit_with(&mut Children { view: self, scope, depth });
            }
            Expression::Identifier(_)
            | Expression::Literal(_)
            | Expression::RegExpLiteral(_)
            | Expression::This(_)
            | Expression::ArrowFunction(_)
            | Expression::AsyncArrowFunction(_)
            | Expression::FunctionExpression(_)
            | Expression::AsyncFunctionExpression(_) => {}
            _ => self.row("runtime", "", self.line(e), depth),
        }
        self.nesting -= 1;
    }
    fn callback_has_steps(&mut self, arg: &'a Expression, scope: &Scope<'a>, line: i64, depth: usize) -> bool {
        let (body, captured) = match arg {
            Expression::ArrowFunction(f) => (f.body().statements(), scope),
            Expression::AsyncArrowFunction(f) => (f.body().statements(), scope),
            Expression::Identifier(id) => {
                let Some(helper) = scope.helpers.get(&id.sym()) else {
                    return matches!(
                        text(self.names, id.sym()).as_str(),
                        "agent" | "approval" | "output" | "phase" | "workflow" | "parallel" | "pipeline"
                    );
                };
                (helper.body, &helper.captured)
            }
            _ => return false,
        };
        let before = self.rows.len();
        self.block(body, Scope { site: Some(line), ..captured.clone() }, depth);
        let has_steps = self.rows.len() > before;
        self.rows.truncate(before);
        has_steps
    }
    fn call(&mut self, c: &'a Call, scope: &Scope<'a>, depth: usize) {
        let line = scope.site.unwrap_or_else(|| self.line(c.function()));
        self.expr(c.function(), scope, depth);
        for arg in c.args() {
            self.expr(arg, scope, depth);
        }
        let Expression::Identifier(id) = c.function() else {
            if c.args().iter().any(|arg| self.callback_has_steps(arg, scope, line, depth)) {
                self.row("runtime", "", line, depth);
            }
            return;
        };
        let name = text(self.names, id.sym());
        if let Some(f) = scope.helpers.get(&id.sym()) {
            if !f.args.is_simple() {
                self.row("runtime", "", line, depth);
                return;
            }
            let mut inner = Scope { site: Some(line), caught: scope.caught, ..f.captured.clone() };
            for param in f.args.as_ref() {
                if let Binding::Identifier(id) = param.variable().binding() {
                    inner.helpers.remove(&id.sym());
                    inner.labels.remove(&id.sym());
                }
            }
            for (p, v) in f.args.as_ref().iter().zip(c.args()) {
                if let Binding::Identifier(id) = p.variable().binding()
                    && let Some(s) = match v {
                        Expression::Identifier(arg) => scope.labels.get(&arg.sym()).cloned(),
                        _ => string_lit(v, self.names),
                    }
                {
                    inner.labels.insert(id.sym(), s);
                }
            }
            self.block(f.body, inner, depth);
            return;
        }
        match name.as_str() {
            "agent" => {
                let label = if let Some(Expression::ObjectLiteral(o)) = c.args().get(1) {
                    o.properties().iter().find_map(|p| {
                        let PropertyDefinition::Property(k, v) = p else { return None };
                        if key_text(k, self.names) != Some("label") {
                            return None;
                        }
                        match v {
                            Expression::Identifier(i) => scope.labels.get(&i.sym()).cloned(),
                            _ => string_lit(v, self.names),
                        }
                    })
                } else {
                    None
                };
                self.row("agent", label.as_deref().unwrap_or(""), line, depth);
            }
            "approval" => {
                let mut first = c.args().first();
                let mut dynamic = false;
                while let Some(Expression::Binary(b)) = first {
                    if b.op().to_string() != "+" {
                        break;
                    }
                    first = Some(b.lhs());
                    dynamic = true;
                }
                let mut title = first.and_then(|v| string_lit(v, self.names)).unwrap_or_default();
                if dynamic && !title.is_empty() {
                    title.push('…');
                }
                self.row("approval", &title, line, depth);
            }
            "output" | "phase" | "workflow" => self.row(
                &name,
                &c.args().first().and_then(|a| string_lit(a, self.names)).unwrap_or_default(),
                line,
                depth,
            ),
            "log" => {}
            global if ALLOWED.contains(&global) => {}
            _ => self.row("runtime", "", line, depth),
        }
    }
}

// Visit evaluated children in source order, stopping at each expression so that
// branching and call-site expansion stay under the same traversal budget.
struct Children<'v, 'a> {
    view: &'v mut View<'a>,
    scope: &'v Scope<'a>,
    depth: usize,
}

impl<'a> Visitor<'a> for Children<'_, 'a> {
    type BreakTy = ();

    fn visit_expression(&mut self, expr: &'a Expression) -> ControlFlow<()> {
        self.view.expr(expr, self.scope, self.depth);
        if self.view.left == 0 { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }

    fn visit_function_body(&mut self, _: &'a boa_ast::function::FunctionBody) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::presentation;
    #[test]
    fn preview_tracks_calls_instead_of_running_a_helper_or_listing_its_definition() {
        let script = r#"export const meta = {name:"Review"}
const step = async (label) => {
    const result = await agent("review", {label:label})
    return result
}
const unused = async () => await approval("unused")
await step("Plan")
if (args.input) {
    await approval("Ship?")
    await step("Ship")
} else {
    await step("Keep")
}
return "done""#;
        let (_, rows) = presentation(|_| true, script);
        let kinds: Vec<_> = rows.iter().map(|v| v["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["agent", "if", "approval", "agent", "else", "agent", "return"], "{rows:?}");
        assert_eq!(rows[0]["line"], 7);
        assert_eq!(rows[0]["label"], "Plan");
        assert_eq!(rows[3]["label"], "Ship");
        assert_eq!(rows[5]["depth"], 1);
    }
    #[test]
    fn preview_marks_dynamic_calls_loops_and_recursion_without_expanding_forever() {
        let (_, rows) = presentation(
            |_| true,
            r#"export const meta = {name:"Check"}
const step=async (fn) => {await fn()}
await step(args.handler)
for(const item of args.items) await approval(item)
return "done""#,
        );
        assert_eq!(rows.iter().filter(|r| r["kind"] == "runtime").count(), 2, "{rows:?}");
        assert_eq!(presentation(|_| true, "broken").1, Vec::<serde_json::Value>::new());
        // Project workflows use recursive helpers. Preview the call once without evaluating it.
        let (_, rows) = presentation(
            |_| true,
            r#"export const meta={name:"Recur"}
const recurse=async()=>await recurse()
await recurse()
await approval("Continue")"#,
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["kind"], "runtime");
        assert_eq!(rows[0]["line"], 3);
        assert_eq!(rows[1]["kind"], "approval");
    }
}

#[cfg(test)]
#[test]
fn local_predicates_do_not_turn_static_checks_into_runtime_steps() {
    let (_, rows) = super::presentation(
        |_| true,
        r#"export const meta = {name:"Review"}
const valid = v => typeof v === "string" && v.length > 0
const check = v => valid(v) && v.length < 12
const step = async (label) => {
  const r = await agent("Review", {label:label})
  if (!check(r)) throw Error("Missing")
}
if (!valid(args.input)) throw Error("Invalid")
await step("Review")
return "done""#,
    );
    let kinds: Vec<_> = rows.iter().map(|v| v["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["if", "stop", "agent", "return"]);
}

#[cfg(test)]
#[test]
fn a_bare_return_ends_only_the_guarded_path() {
    let (_, rows) = super::presentation(
        |_| true,
        r#"export const meta = {name:"Guard"}
if (!args.input) return;
await approval("Ship?")
return "done""#,
    );
    let graph = super::preview_layout(&crate::model::default_graph(), &rows);
    assert_eq!(rows[1]["kind"], "return");
    assert!(!graph.edges.iter().any(|e| e.from == "preview-2"));
    assert!(
        graph.edges.iter().any(|e| e.from == "preview-1" && e.to == "preview-3" && e.branch == Some(super::Branch::No))
    );
}

#[cfg(test)]
#[test]
fn approvals_in_evaluated_children_keep_source_order() {
    let (_, rows) = super::presentation(
        |_| true,
        r#"export const meta = {name:"Nested"}
const obj = {ok: await approval("Object")}
const msg = `result ${await approval("Template")}`
const answer = (await approval("Target")).value
return "done""#,
    );
    let labels: Vec<_> =
        rows.iter().filter(|r| r["kind"] == "approval").map(|r| r["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Object", "Template", "Target"], "{rows:?}");
}

#[cfg(test)]
#[test]
fn a_caught_throw_keeps_the_recovery_approval_reachable() {
    let (_, rows) = super::presentation(
        |_| true,
        r#"export const meta = {name:"Recover"}
try { throw "retry" } catch (e) { await approval("Recover?") }
return "done""#,
    );
    let graph = super::preview_layout(&crate::model::default_graph(), &rows);
    let kinds: Vec<_> = rows.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["runtime", "catch", "approval", "return"]);
    for (from, to) in [("preview-1", "preview-2"), ("preview-2", "preview-3"), ("preview-3", "preview-4")] {
        assert!(graph.edges.iter().any(|e| e.from == from && e.to == to));
    }
}

#[cfg(test)]
#[test]
fn callbacks_that_can_run_steps_are_dynamic_but_builtins_are_not() {
    let (_, rows) = super::presentation(
        |_| true,
        r#"export const meta = {name:"Callbacks"}
const step = async (item) => await agent(item)
const seen = new Set()
if (isNaN(parseInt(args.input))) throw new Error("Invalid")
await new Promise(r => setTimeout(r, 1000))
await Promise.all(args.items.map(i => agent(i)))
args.items.forEach(step)
args.items.map(i => i.trim())
const valid = v => typeof v === "string" && v.trim().length > 0
args.items.every(valid)
return "done""#,
    );
    let dynamic: Vec<_> = rows.iter().filter(|r| r["kind"] == "runtime").map(|r| r["line"].as_i64().unwrap()).collect();
    assert_eq!(dynamic, [6, 7], "{rows:?}");
}

#[cfg(test)]
#[test]
fn returning_from_try_keeps_the_handler_and_finally_reachable() {
    let (_, rows) = super::presentation(
        |_| true,
        r#"export const meta = {name:"Recover"}
try { return await agent("Check") } catch (e) { await approval("Recover?"); return }
finally { await approval("Cleanup?") }"#,
    );
    let graph = super::preview_layout(&crate::model::default_graph(), &rows);
    assert_eq!(rows.iter().filter(|r| r["kind"] == "approval").count(), 2, "{rows:?}");
    for node in graph.nodes.iter().skip(1) {
        assert!(graph.edges.iter().any(|edge| edge.to == node.id), "{rows:?}");
    }
}
