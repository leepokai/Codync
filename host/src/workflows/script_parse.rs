//! Parse a workflow script with boa and decide whether it is still a canvas.

use super::draw::{self, Step};
use crate::workflows::executor::Request;
use crate::workflows::graph::{BotState, Problem};
use crate::workflows::limits::{MAX_DESCRIPTION, MAX_PHASE_TITLE, MAX_SCRIPT_CHARS, MAX_TITLE, SCRIPT_PARSE_DEPTH};
use anyhow::{Result, bail};
use boa_ast::declaration::{Binding, Declaration, ExportDeclaration, LexicalDeclaration, VariableList};
use boa_ast::expression::access::{PropertyAccess, PropertyAccessField};
use boa_ast::expression::literal::{LiteralKind, ObjectLiteral, PropertyDefinition};
use boa_ast::expression::{Call, Expression, Identifier};
use boa_ast::function::FormalParameterList;
use boa_ast::operations::bound_names;
use boa_ast::property::PropertyName;
use boa_ast::statement::Statement;
use boa_ast::statement::iteration::{ForLoop, ForLoopInitializer, IterableLoopInitializer};
use boa_ast::{ModuleItem, StatementListItem};
use boa_interner::{Interner, Sym};
use boa_parser::{Parser, Source};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};

pub struct Meta {
    pub name: String,
    pub phases: Vec<String>,
}

pub enum Kind {
    Static(Vec<Step>),
    Dynamic,
}

pub struct Checked {
    pub meta: Meta,
    pub kind: Kind,
    pub agents: Vec<Request>,
    pub children: BTreeSet<String>,
}

const PARAMS: [&str; 9] = ["budget", "agent", "parallel", "pipeline", "phase", "log", "args", "approval", "output"];
pub(super) const ALLOWED: [&str; 26] = [
    "encodeURIComponent",
    "unescape",
    "undefined",
    "setTimeout",
    "clearTimeout",
    "Set",
    "Map",
    "console",
    "RegExp",
    "JSON",
    "Object",
    "Array",
    "String",
    "Number",
    "Boolean",
    "Promise",
    "Error",
    "TypeError",
    "RangeError",
    "Math",
    "parseInt",
    "parseFloat",
    "isNaN",
    "isFinite",
    "Infinity",
    "match",
];
const FORBIDDEN: [&str; 17] = [
    "eval",
    "Function",
    "require",
    "process",
    "Deno",
    "Bun",
    "fetch",
    "XMLHttpRequest",
    "WebSocket",
    "Date",
    "setInterval",
    "queueMicrotask",
    "crypto",
    "globalThis",
    "Proxy",
    "Reflect",
    "WebAssembly",
];

pub fn meta_name(script: &str) -> Option<String> {
    let (meta, _) = super::format::parts(script).ok()?;
    let mut interner = Interner::default();
    let mut parser = Parser::new(Source::from_bytes(meta.as_bytes()));
    let module = parser.parse_module(&boa_ast::scope::Scope::new_global(), &mut interner).ok()?;
    meta_of(&module, &interner).ok().map(|meta| meta.name)
}

pub fn presentation(script: &str) -> (Vec<String>, Vec<Value>) {
    inspect_with(script, true).map(|(c, rows)| (c.meta.phases, rows)).unwrap_or_default()
}

pub fn check(script: &str, bots: &impl Fn(&str) -> BotState) -> Result<Checked> {
    let checked = inspect(script)?;
    for request in &checked.agents {
        let Some(bot) = request.bot.as_deref() else { continue };
        if !bot.is_empty() && !matches!(bots(bot), BotState::Ok) {
            bail!("Choose a bot for this step");
        }
    }
    Ok(checked)
}

pub(super) fn inspect(script: &str) -> Result<Checked> {
    inspect_with(script, false).map(|(checked, _)| checked)
}

fn inspect_with(script: &str, preview: bool) -> Result<(Checked, Vec<Value>)> {
    if script.chars().count() > MAX_SCRIPT_CHARS {
        bail!("This script is too long");
    }
    if !brackets_fit(script) {
        bail!("This script is nested too deeply");
    }
    let owned = script.to_owned();
    let built = std::thread::Builder::new()
        .name("workflow-parse".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || parse_checked(&owned, preview))
        .map_err(|_| anyhow::anyhow!("This script couldn't be read"))?;
    built.join().map_err(|_| anyhow::anyhow!("This script is nested too deeply"))?
}

fn parse_checked(script: &str, preview: bool) -> Result<(Checked, Vec<Value>)> {
    let (meta, body) = super::format::parts(script)?;
    let gap = &script[meta.len()..script.len() - body.len()];
    let shift = 2 - i64::try_from(gap.bytes().filter(|b| *b == b'\n').count())?;
    let wrapped = format!("{meta};\nexport default async function ({{ {} }}) {{\n{body}\n}}", PARAMS.join(", "));
    let script = wrapped.as_str();
    let mut interner = Interner::default();
    let mut parser = Parser::new(Source::from_bytes(script.as_bytes()));
    let module = parser
        .parse_module(&boa_ast::scope::Scope::new_global(), &mut interner)
        .map_err(|_| anyhow::anyhow!("This script couldn't be read"))?;
    if module.items().items().len() != 2 {
        bail!("This script couldn't be read");
    }
    let mut forbidden = Forbid {
        interner: &interner,
        declared: HashSet::new(),
        agents: Vec::new(),
        calls: 0,
        children: BTreeSet::new(),
        constants: HashMap::new(),
    };
    forbidden.module(&module)?;
    for (_, schema) in &forbidden.agents {
        if let Some(schema) = schema {
            validate_schema(schema)?;
        }
    }
    let meta = meta_of(&module, &interner)?;
    let body = function_body(&module, &interner)?;
    let drawn = draw::steps(body, &interner, &node_comments(script));
    // A call it leaves out, such as one in what the script returns, keeps the script as it is written.
    let whole = drawn.filter(|steps| draw::calls(steps) == forbidden.calls);
    let kind = whole.filter(|_| forbidden.children.is_empty()).map_or(Kind::Dynamic, Kind::Static);
    let agents = forbidden.agents.into_iter().map(|(bot, _)| bot).collect();
    let rows =
        if preview && matches!(kind, Kind::Dynamic) { super::preview::rows(body, &interner, shift) } else { vec![] };
    Ok((Checked { meta, kind, agents, children: forbidden.children }, rows))
}

/// Bracket depth outside strings and comments. The recursive parser never sees a deeper tree.
fn brackets_fit(script: &str) -> bool {
    let bytes = script.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut line = false;
    let mut block = false;
    while i < bytes.len() {
        let byte = bytes[i];
        if line {
            if byte == b'\n' {
                line = false;
            }
            i += 1;
            continue;
        }
        if block {
            if byte == b'*' && bytes.get(i + 1) == Some(&b'/') {
                block = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(mark) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == mark {
                quote = None;
            } else if mark == b'`' && byte == b'$' && bytes.get(i + 1) == Some(&b'{') {
                quote = None;
                depth += 1;
                if depth > SCRIPT_PARSE_DEPTH {
                    return false;
                }
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if byte == b'/' && bytes.get(i + 1) == Some(&b'/') {
            line = true;
            i += 2;
            continue;
        }
        if byte == b'/' && bytes.get(i + 1) == Some(&b'*') {
            block = true;
            i += 2;
            continue;
        }
        if byte == b'\'' || byte == b'"' || byte == b'`' {
            quote = Some(byte);
            i += 1;
            continue;
        }
        if byte == b'(' || byte == b'[' || byte == b'{' {
            depth += 1;
            if depth > SCRIPT_PARSE_DEPTH {
                return false;
            }
        } else if byte == b')' || byte == b']' || byte == b'}' {
            depth = depth.saturating_sub(1);
        }
        i += 1;
    }
    true
}

/// What a script uses without having it.
fn unavailable(name: &str) -> anyhow::Error {
    Problem { kind: "unavailable", message: format!("This script uses \"{name}\", which isn't available") }.into()
}

struct Forbid<'a> {
    interner: &'a Interner,
    declared: HashSet<String>,
    agents: Vec<(Request, Option<Value>)>,
    children: BTreeSet<String>,
    constants: HashMap<Sym, Expression>,
    /// How many calls it makes of what the host provides.
    calls: usize,
}

impl Forbid<'_> {
    fn module(&mut self, module: &boa_ast::Module) -> Result<()> {
        for item in module.items().items() {
            match item {
                ModuleItem::ImportDeclaration(_) => return Err(unavailable("import")),
                ModuleItem::ExportDeclaration(export) => self.export(export)?,
                ModuleItem::StatementListItem(_) => bail!("This script couldn't be read"),
            }
        }
        Ok(())
    }

    fn export(&mut self, export: &ExportDeclaration) -> Result<()> {
        match export {
            ExportDeclaration::Declaration(Declaration::Lexical(LexicalDeclaration::Const(list))) => {
                for var in list.as_ref() {
                    if let Some(init) = var.init() {
                        self.expr(init)?;
                    }
                }
                Ok(())
            }
            ExportDeclaration::DefaultAsyncFunctionDeclaration(fun) => {
                self.params(fun.parameters())?;
                self.items(fun.body().statements())
            }
            _ => Err(unavailable("export")),
        }
    }

    fn params(&mut self, list: &FormalParameterList) -> Result<()> {
        let params = list.as_ref();
        if params.len() != 1 || params[0].is_rest_param() || params[0].init().is_some() {
            bail!("This script couldn't be read");
        }
        let Binding::Pattern(boa_ast::pattern::Pattern::Object(pattern)) = params[0].variable().binding() else {
            bail!("This script couldn't be read");
        };
        for element in pattern.bindings() {
            let boa_ast::pattern::ObjectPatternElement::SingleName { name, ident, default_init } = element else {
                bail!("This script couldn't be read");
            };
            if default_init.is_some() {
                bail!("This script couldn't be read");
            }
            let PropertyName::Literal(sym) = name else { bail!("This script couldn't be read") };
            let key = self.text(sym.sym());
            if !PARAMS.contains(&key.as_str()) || self.text(ident.sym()) != key {
                bail!("This script couldn't be read");
            }
            self.declared.insert(key);
        }
        Ok(())
    }

    fn items(&mut self, items: &[StatementListItem]) -> Result<()> {
        // A closure may read a lexical binding declared later in this block.
        // Boa still enforces the temporal dead zone when the script runs.
        let mut names = Vec::new();
        for item in items {
            if let StatementListItem::Declaration(decl) = item
                && let Declaration::Lexical(lex) = decl.as_ref()
            {
                for variable in lex.variable_list().as_ref() {
                    names.extend(bound_names(variable));
                }
            }
        }
        self.with_bindings(names, |this| this.visit_items(items))
    }

    fn with_bindings(&mut self, names: Vec<Sym>, visit: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let mut previous = Vec::new();
        for name in names {
            let fresh = self.declared.insert(self.text(name));
            previous.push((name, fresh, self.constants.remove(&name)));
        }
        let result = visit(self);
        for (name, fresh, value) in previous.into_iter().rev() {
            if fresh {
                self.declared.remove(&self.text(name));
            }
            if let Some(value) = value {
                self.constants.insert(name, value);
            } else {
                self.constants.remove(&name);
            }
        }
        result
    }

    fn visit_items(&mut self, items: &[StatementListItem]) -> Result<()> {
        for item in items {
            match item {
                StatementListItem::Statement(statement) => self.stmt(statement)?,
                StatementListItem::Declaration(declaration) => {
                    let Declaration::Lexical(lex) = declaration.as_ref() else { return Err(unavailable("Function")) };
                    if let LexicalDeclaration::Const(vars) = lex {
                        for v in vars.as_ref() {
                            if let (Binding::Identifier(name), Some(init)) = (v.binding(), v.init())
                                && matches!(init, Expression::Literal(_) | Expression::ObjectLiteral(_))
                            {
                                self.constants.insert(name.sym(), init.clone());
                            }
                        }
                    }
                    self.variables(lex.variable_list())?;
                }
            }
        }
        Ok(())
    }

    fn variables(&mut self, list: &VariableList) -> Result<()> {
        for var in list.as_ref() {
            if let Some(init) = var.init() {
                self.expr(init)?;
            }
            self.declare(bound_names(var));
        }
        Ok(())
    }

    /// Register names visible to the expression visitor.
    fn declare(&mut self, names: Vec<Sym>) {
        for name in names {
            self.declared.insert(self.text(name));
        }
    }

    fn loop_body(&mut self, initializer: &IterableLoopInitializer, body: &Statement) -> Result<()> {
        match initializer {
            IterableLoopInitializer::Let(name) | IterableLoopInitializer::Const(name) => {
                return self.with_bindings(bound_names(name), |this| this.stmt(body));
            }
            IterableLoopInitializer::Var(var) => self.declare(bound_names(var)),
            IterableLoopInitializer::Identifier(_)
            | IterableLoopInitializer::Access(_)
            | IterableLoopInitializer::Pattern(_) => {}
        }
        self.stmt(body)
    }

    fn stmt(&mut self, statement: &Statement) -> Result<()> {
        match statement {
            Statement::Block(block) => self.items(block.statement_list().statements()),
            Statement::If(stmt) => {
                self.expr(stmt.cond())?;
                self.stmt(stmt.body())?;
                if let Some(else_node) = stmt.else_node() {
                    self.stmt(else_node)?;
                }
                Ok(())
            }
            Statement::Return(ret) => {
                if let Some(target) = ret.target() {
                    self.expr(target)?;
                }
                Ok(())
            }
            Statement::Expression(expr) => self.expr(expr),
            Statement::Empty => Ok(()),
            Statement::ForLoop(loop_) => {
                if let Some(ForLoopInitializer::Lexical(lex)) = loop_.init() {
                    self.with_bindings(bound_names(lex.declaration()), |this| this.for_loop(loop_))
                } else {
                    self.for_loop(loop_)
                }
            }
            Statement::ForInLoop(loop_) => {
                self.expr(loop_.target())?;
                self.loop_body(loop_.initializer(), loop_.body())
            }
            Statement::ForOfLoop(loop_) => {
                self.expr(loop_.iterable())?;
                self.loop_body(loop_.initializer(), loop_.body())
            }
            Statement::Try(node) => {
                self.items(node.block().statement_list().statements())?;
                if let Some(catch) = node.catch() {
                    self.with_bindings(catch.parameter().map(bound_names).unwrap_or_default(), |this| {
                        this.items(catch.block().statement_list().statements())
                    })?;
                }
                if let Some(finally) = node.finally() {
                    self.items(finally.block().statement_list().statements())?;
                }
                Ok(())
            }
            Statement::Switch(node) => {
                self.expr(node.val())?;
                for case in node.cases() {
                    if let Some(condition) = case.condition() {
                        self.expr(condition)?;
                    }
                    self.items(case.body().statements())?;
                }
                Ok(())
            }
            _ => {
                self.walk_stmt_loose(statement)?;
                Ok(())
            }
        }
    }

    fn for_loop(&mut self, loop_: &ForLoop) -> Result<()> {
        match loop_.init() {
            Some(ForLoopInitializer::Expression(expr)) => self.expr(expr)?,
            Some(ForLoopInitializer::Var(var)) => self.variables(&var.0)?,
            Some(ForLoopInitializer::Lexical(lex)) => self.variables(lex.declaration().variable_list())?,
            None => {}
        }
        if let Some(condition) = loop_.condition() {
            self.expr(condition)?;
        }
        if let Some(final_expr) = loop_.final_expr() {
            self.expr(final_expr)?;
        }
        self.stmt(loop_.body())
    }

    /// A few statement shapes this file does not model. The walk is not the sandbox: loop, time,
    /// and memory limits on the script process are.
    fn walk_stmt_loose(&mut self, statement: &Statement) -> Result<()> {
        match statement {
            Statement::Var(var) => self.variables(&var.0),
            Statement::Throw(throw) => self.expr(throw.target()),
            Statement::WhileLoop(loop_) => {
                self.expr(loop_.condition())?;
                self.stmt(loop_.body())
            }
            Statement::DoWhileLoop(loop_) => {
                self.stmt(loop_.body())?;
                self.expr(loop_.cond())
            }
            _ => Ok(()),
        }
    }

    fn expr(&mut self, expr: &Expression) -> Result<()> {
        match expr {
            Expression::Identifier(id) if self.text(id.sym()) == "agent" => bail!("call agent directly"),
            Expression::Identifier(id) => self.ident(*id),
            Expression::ArrayLiteral(array) => {
                for item in array.as_ref().iter().flatten() {
                    self.expr(item)?;
                }
                Ok(())
            }
            Expression::ObjectLiteral(object) => self.object(object),
            Expression::Call(call) => self.call(call),
            Expression::Await(wait) => self.expr(wait.target()),
            Expression::PropertyAccess(access) => self.access(access),
            Expression::Binary(binary) => {
                self.expr(binary.lhs())?;
                self.expr(binary.rhs())
            }
            Expression::Unary(unary) => self.expr(unary.target()),
            Expression::Conditional(cond) => {
                self.expr(cond.condition())?;
                self.expr(cond.if_true())?;
                self.expr(cond.if_false())
            }
            Expression::ArrowFunction(arrow) => self.fn_body(arrow.parameters(), arrow.body().statements()),
            Expression::AsyncArrowFunction(arrow) => self.fn_body(arrow.parameters(), arrow.body().statements()),
            Expression::FunctionExpression(fun) => self.fn_body(fun.parameters(), fun.body().statements()),
            Expression::AsyncFunctionExpression(fun) => self.fn_body(fun.parameters(), fun.body().statements()),
            Expression::New(new) => {
                self.expr(new.constructor())?;
                for arg in new.arguments() {
                    self.expr(arg)?;
                }
                Ok(())
            }
            Expression::TemplateLiteral(template) => {
                for element in template.elements() {
                    if let boa_ast::expression::literal::TemplateElement::Expr(expr) = element {
                        self.expr(expr)?;
                    }
                }
                Ok(())
            }
            Expression::Parenthesized(inner) => self.expr(inner.expression()),
            Expression::This(_) => Err(unavailable("globalThis")),
            _ => Ok(()),
        }
    }

    fn fn_body(&mut self, params: &FormalParameterList, body: &[StatementListItem]) -> Result<()> {
        self.with_bindings(bound_names(params), |this| this.items(body))
    }

    fn object(&mut self, object: &ObjectLiteral) -> Result<()> {
        for prop in object.properties() {
            if let PropertyDefinition::Property(_, expr) = prop {
                self.expr(expr)?;
            }
        }
        Ok(())
    }

    fn access(&mut self, access: &PropertyAccess) -> Result<()> {
        let PropertyAccess::Simple(simple) = access else {
            return Ok(());
        };
        self.expr(simple.target())?;
        if let (Expression::Identifier(id), PropertyAccessField::Const(field)) = (simple.target(), simple.field())
            && self.text(id.sym()) == "Math"
            && self.text(field.sym()) == "random"
        {
            return Err(unavailable("Math.random"));
        }
        Ok(())
    }

    fn call(&mut self, call: &Call) -> Result<()> {
        if let Expression::Identifier(id) = call.function() {
            let name = self.text(id.sym());
            if PARAMS.contains(&name.as_str()) {
                self.calls += 1;
            }
            if name == "agent" {
                match call.args() {
                    [_] => self.agents.push((Request::default(), None)),
                    [_, options] => {
                        let variants = variants(options, &self.constants, self.interner)?;
                        let mut labels = HashSet::new();
                        for variant in variants {
                            let mut request = agent_request(&variant, self.interner)?;
                            request.repeated_label_in_call = !labels.insert(request.label.clone());
                            self.agents.push((request, object_schema(&variant, self.interner)));
                        }
                    }
                    _ => bail!("use agent(prompt, options)"),
                }
            }
            if name == "workflow" {
                self.children.insert(child(call.args(), self.interner)?);
                self.calls += 1;
                if self.children.len() > 16 {
                    bail!("too many nested workflows")
                }
            }
        }
        if !matches!(call.function(),Expression::Identifier(id) if matches!(self.text(id.sym()).as_str(),"agent"|"workflow"))
        {
            self.expr(call.function())?;
        }
        for arg in call.args() {
            self.expr(arg)?;
        }
        Ok(())
    }

    fn ident(&mut self, id: Identifier) -> Result<()> {
        let name = self.text(id.sym());
        if FORBIDDEN.contains(&name.as_str()) || name == "workflow" {
            return Err(unavailable(&name));
        }
        if self.declared.contains(&name) || ALLOWED.contains(&name.as_str()) {
            return Ok(());
        }
        Err(unavailable(&name))
    }

    fn text(&self, sym: Sym) -> String {
        self.interner.resolve_expect(sym).utf8().unwrap_or("").to_owned()
    }
}

fn meta_of(module: &boa_ast::Module, interner: &Interner) -> Result<Meta> {
    let mut found = None;
    for item in module.items().items() {
        let ModuleItem::ExportDeclaration(export) = item else { continue };
        let ExportDeclaration::Declaration(Declaration::Lexical(LexicalDeclaration::Const(list))) = export.as_ref()
        else {
            continue;
        };
        for var in list.as_ref() {
            let Binding::Identifier(id) = var.binding() else { continue };
            if interner.resolve_expect(id.sym()).utf8() != Some("meta") {
                continue;
            }
            let Some(Expression::ObjectLiteral(object)) = var.init() else {
                bail!("the workflow meta must be a literal");
            };
            found = Some(read_meta(object, interner)?);
        }
    }
    found.ok_or_else(|| anyhow::anyhow!("the workflow meta must be a literal"))
}

fn read_meta(object: &ObjectLiteral, interner: &Interner) -> Result<Meta> {
    let mut name = None;
    let mut description = String::new();
    let mut phases = Vec::new();
    for prop in object.properties() {
        let PropertyDefinition::Property(key, expr) = prop else {
            bail!("the workflow meta must be a literal");
        };
        let Some(sym) = key.literal() else { bail!("the workflow meta must be a literal") };
        let key = interner.resolve_expect(sym.sym()).utf8().unwrap_or("");
        match key {
            "name" => name = Some(expect_string(expr, interner)?),
            "description" => description = expect_string(expr, interner)?,
            "whenToUse" | "model" => {
                expect_string(expr, interner)?;
            }
            "phases" => phases = expect_phases(expr, interner)?,
            _ => bail!("the workflow meta must be a literal"),
        }
    }
    let Some(name) = name.filter(|n| !n.is_empty() && n.chars().count() <= MAX_TITLE) else {
        bail!("the workflow meta must be a literal");
    };
    if description.chars().count() > MAX_DESCRIPTION {
        bail!("the workflow meta must be a literal");
    }
    Ok(Meta { name, phases })
}

fn expect_phases(expr: &Expression, interner: &Interner) -> Result<Vec<String>> {
    let Expression::ArrayLiteral(array) = expr else { bail!("the workflow meta must be a literal") };
    let mut titles = Vec::new();
    for element in array.as_ref() {
        let Some(Expression::ObjectLiteral(object)) = element else { bail!("the workflow meta must be a literal") };
        let mut title = None;
        for prop in object.properties() {
            let PropertyDefinition::Property(key, value) = prop else {
                bail!("the workflow meta must be a literal");
            };
            if matches!(key_text(key, interner), Some("detail" | "model")) {
                expect_string(value, interner)?;
                continue;
            }
            if key_text(key, interner) != Some("title") {
                bail!("the workflow meta must be a literal");
            }
            title = Some(expect_string(value, interner)?);
        }
        let Some(title) = title.filter(|t| !t.is_empty() && t.chars().count() <= MAX_PHASE_TITLE) else {
            bail!("the workflow meta must be a literal");
        };
        titles.push(title);
    }
    Ok(titles)
}

fn expect_string(expr: &Expression, interner: &Interner) -> Result<String> {
    string_lit(expr, interner).ok_or_else(|| anyhow::anyhow!("the workflow meta must be a literal"))
}

pub(super) fn string_lit(expr: &Expression, interner: &Interner) -> Option<String> {
    let Expression::Literal(literal) = expr else { return None };
    let LiteralKind::String(sym) = literal.kind() else { return None };
    Some(interner.resolve_expect(*sym).utf8()?.to_owned())
}

fn function_body<'a>(module: &'a boa_ast::Module, interner: &Interner) -> Result<&'a [StatementListItem]> {
    let mut found = None;
    for item in module.items().items() {
        if let ModuleItem::ExportDeclaration(export) = item
            && let ExportDeclaration::DefaultAsyncFunctionDeclaration(fun) = export.as_ref()
        {
            let params = fun.parameters().as_ref();
            if params.len() != 1 {
                bail!("This script couldn't be read");
            }
            let _ = interner;
            found = Some(fun.body().statements());
        }
    }
    found.ok_or_else(|| anyhow::anyhow!("This script couldn't be read"))
}

pub(super) fn text(interner: &Interner, sym: Sym) -> String {
    interner.resolve_expect(sym).utf8().unwrap_or("").to_owned()
}

/// The text of a plain (non-computed) property key.
pub(super) fn key_text<'a>(key: &PropertyName, interner: &'a Interner) -> Option<&'a str> {
    key.literal().and_then(|id| interner.resolve_expect(id.sym()).utf8())
}

fn node_comments(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let start = i + 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            let comment = src[start..i].trim();
            if let Some(id) = comment.strip_prefix("@node ") {
                let id = id.trim();
                if !id.is_empty() && !id.contains(char::is_whitespace) {
                    out.push(id.to_owned());
                }
            }
            continue;
        }
        i += 1;
    }
    out
}

pub(super) fn agent_bot(options: &Expression, interner: &Interner) -> Result<String> {
    agent_request(options, interner)?.bot.ok_or_else(|| anyhow::anyhow!("a canvas step needs a bot"))
}

fn agent_request(options: &Expression, interner: &Interner) -> Result<Request> {
    let Expression::ObjectLiteral(object) = options else { bail!("use literal workflow options") };
    let mut request = Request::default();
    let mut seen = HashSet::new();
    for property in object.properties() {
        let PropertyDefinition::Property(key, value) = property else { bail!("use literal workflow options") };
        let Some(key) = key_text(key, interner).filter(|k| seen.insert(*k)) else { bail!("ambiguous workflow option") };
        let text =
            || string_lit(value, interner).ok_or_else(|| anyhow::anyhow!("use a literal workflow agent setting"));
        match key {
            "bot" => request.bot = Some(text()?),
            "model" => request.model = Some(text()?),
            "agentType" => request.agent_type = Some(text()?),
            "disallowedTools" => {
                request.disallowed_tools = serde_json::from_value(
                    literal_json(value, interner)
                        .ok_or_else(|| anyhow::anyhow!("use literal workflow tool restrictions"))?,
                )?;
            }
            "bashCommandClamp" => bail!("this harness cannot enforce bashCommandClamp"),
            "isolation" => request.isolation = Some(text()?),
            "effort" => request.effort = Some(text()?),
            "harness" => {
                request.harness = Some(serde_json::from_value(
                    literal_json(value, interner).ok_or_else(|| anyhow::anyhow!("use a literal harness"))?,
                )?);
            }
            "label" => request.label = string_lit(value, interner),
            "required" if matches!(literal_json(value, interner), Some(Value::Bool(_))) => {}
            "schema" | "phase" => {}
            _ => bail!("unsupported workflow option"),
        }
    }
    request.check_draft()?;
    Ok(request)
}

fn object_schema(expr: &Expression, interner: &Interner) -> Option<Value> {
    let Expression::ObjectLiteral(object) = expr else { return None };
    for prop in object.properties() {
        let PropertyDefinition::Property(key, value) = prop else { continue };
        if key_text(key, interner) == Some("schema") {
            return literal_json(value, interner);
        }
    }
    None
}

pub(super) fn literal_json(expr: &Expression, interner: &Interner) -> Option<Value> {
    match expr {
        Expression::Literal(literal) => match literal.kind() {
            LiteralKind::String(sym) => Some(json!(interner.resolve_expect(*sym).utf8()?)),
            LiteralKind::Num(n) => serde_json::Number::from_f64(*n).map(Value::Number),
            LiteralKind::Int(n) => Some(json!(n)),
            LiteralKind::Bool(b) => Some(json!(b)),
            LiteralKind::Null => Some(Value::Null),
            _ => None,
        },
        Expression::ArrayLiteral(array) => {
            let mut items = Vec::new();
            for element in array.as_ref() {
                items.push(literal_json(element.as_ref()?, interner)?);
            }
            Some(Value::Array(items))
        }
        Expression::ObjectLiteral(object) => {
            let mut map = Map::new();
            for prop in object.properties() {
                let PropertyDefinition::Property(key, value) = prop else { return None };
                let key = key_text(key, interner)?.to_owned();
                map.insert(key, literal_json(value, interner)?);
            }
            Some(Value::Object(map))
        }
        _ => None,
    }
}

fn validate_schema(value: &Value) -> Result<()> {
    crate::workflows::script_run::validator(value).map(drop)
}

fn child(args: &[Expression], interner: &Interner) -> Result<String> {
    let [first, ..] = args else { bail!("use workflow(name, args)") };
    if args.len() > 2 {
        bail!("use workflow(name, args)")
    }
    if let Some(name) = string_lit(first, interner)
        && !name.trim().is_empty()
        && !name.contains(['/', '\\'])
        && name.len() <= 160
    {
        return Ok(name);
    }
    if let Expression::ObjectLiteral(obj) = first
        && let [PropertyDefinition::Property(key, path)] = obj.properties()
        && key_text(key, interner) == Some("scriptPath")
        && let Some(file) = string_lit(path, interner)
        && let Some(base) = file.strip_prefix(".claude/workflows/").or_else(|| file.strip_prefix(".codync/workflows/"))
        && !base.contains(['/', '\\'])
        && std::path::Path::new(base).extension().is_some_and(|ext| ext == "js")
    {
        return Ok(file);
    }
    bail!("use a literal workflow name or project scriptPath")
}

/// Resolve only known argument shapes. The runtime checks each actual call against
/// the declared choices before asking a worker to open a session.
fn variants(
    options: &Expression,
    constants: &HashMap<Sym, Expression>,
    interner: &Interner,
) -> Result<Vec<Expression>> {
    use boa_ast::Spanned as _;
    let Expression::ObjectLiteral(object) = options else { bail!("use literal workflow options") };
    let mut choices = vec![Vec::new()];
    let mut spread = false;
    for property in object.properties() {
        if let PropertyDefinition::SpreadObject(value) = property {
            if spread {
                bail!("use a single workflow options spread")
            }
            spread = true;
            let value = if let Expression::Parenthesized(p) = value { p.expression() } else { value };
            let branches = match value {
                Expression::Conditional(c) => vec![c.if_true(), c.if_false()],
                Expression::Identifier(id) => {
                    vec![constants.get(&id.sym()).ok_or_else(|| anyhow::anyhow!("use literal workflow options"))?]
                }
                _ => bail!("use literal workflow options"),
            };
            let base = choices.pop().unwrap_or_default();
            for branch in branches {
                let Expression::ObjectLiteral(obj) = branch else { bail!("use literal workflow options") };
                let mut fields = base.clone();
                for field in obj.properties() {
                    let PropertyDefinition::Property(k, _) = field else { bail!("use literal workflow options") };
                    if !matches!(key_text(k, interner), Some("model" | "effort" | "phase" | "schema" | "label")) {
                        bail!("declare workflow permissions directly");
                    }
                    fields.push(field.clone());
                }
                choices.push(fields);
            }
        } else {
            for choice in &mut choices {
                choice.push(property.clone());
            }
        }
    }
    Ok(choices
        .into_iter()
        .map(|mut props| {
            for p in &mut props {
                if let PropertyDefinition::Property(key, value) = p
                    && key_text(key, interner) == Some("model")
                    && let Expression::Identifier(id) = value
                    && let Some(Expression::Literal(lit)) = constants.get(&id.sym())
                {
                    *value = Expression::Literal(lit.clone());
                }
            }
            Expression::ObjectLiteral(ObjectLiteral::new(props, object.span()))
        })
        .collect())
}

#[cfg(test)]
mod project_scripts {
    #[test]
    fn the_project_workflows_declare_their_agents_and_children() {
        let mut errors = Vec::new();
        for (name, script, nested) in [
            ("after-code-change", include_str!("../../../.claude/workflows/after-code-change.js"), false),
            ("release-pr", include_str!("../../../.claude/workflows/release-pr.js"), true),
            ("review-issue-pr", include_str!("../../../.claude/workflows/review-issue-pr.js"), true),
        ] {
            let checked = match super::inspect(script) {
                Ok(checked) => checked,
                Err(e) => {
                    errors.push(format!("{name}: {e}"));
                    continue;
                }
            };
            assert_ne!(checked.agents.len(), 0, "{name}");
            assert_eq!(checked.children.contains("after-code-change"), nested, "{name}");
            let body = super::super::format::parts(script).unwrap().1;
            let source = crate::workflows::composition::wrap(body, &std::collections::BTreeMap::new()).unwrap();
            let mut engine = crate::workflows::script_run::Engine::start(
                &source,
                r#"{"items":[{"kind":"issue","number":42}],"change":"fixture","ship":false}"#,
                None,
            )
            .unwrap();
            let opening = engine.slice(vec![]).unwrap();
            if let Some(error) = opening.fatal {
                errors.push(format!("{name}: {error:?}"));
                continue;
            }
            let step = opening
                .fresh
                .iter()
                .find(|x| x.kind == "agent")
                .unwrap_or_else(|| panic!("{name}: {:?}", opening.output));
            let (answer, expected) = match name {
                "after-code-change" => (
                    serde_json::json!({"tier":"light","reasons":[],"code":false,"subagents":0,"e2e":{"walk":false}}),
                    "no code changed",
                ),
                "release-pr" => (serde_json::json!({"open_prs":[],"nothing_to_release":true}), "nothing"),
                _ => (
                    serde_json::json!({"items":[{"kind":"issue","number":42,"skip":"already handled"}]}),
                    "already handled",
                ),
            };
            let end = engine
                .slice(vec![crate::workflows::script_child::WorkerCall {
                    tokens: 12,
                    index: step.index,
                    status: "done".into(),
                    output: Some(answer.to_string()),
                    error: None,
                    schema: step.schema.clone(),
                }])
                .unwrap();
            assert_eq!(end.fatal, None, "{name}");
            assert!(end.output.as_deref().is_some_and(|o| o.contains(expected)), "{name}: {:?}", end.output);
        }
        assert_eq!(errors, Vec::<String>::new());
    }
}

#[cfg(test)]
#[test]
fn an_inner_model_binding_never_changes_a_later_outer_agent() {
    let script = r#"export const meta={name:"Scope"}
const MODEL = "sonnet"
if (args.alt) {
  const MODEL = "opus"
  await agent("inner", {model:MODEL})
}
return await agent("outer", {model:MODEL})"#;
    let checked = inspect(script).unwrap();
    let models: Vec<_> = checked.agents.iter().map(|r| r.model.as_deref()).collect();
    assert_eq!(models, [Some("opus"), Some("sonnet")]);
    let shadowed = script.replace("const MODEL = \"opus\"", "let MODEL = args.model");
    assert!(inspect(&shadowed).is_err());
    let loop_shadow = r#"export const meta={name:"Scope"}
const MODEL = "sonnet"
for (const MODEL of args.models) await agent("inner", {model: MODEL})"#;
    assert!(inspect(loop_shadow).is_err());
}
