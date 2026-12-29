//! Lint rules for JavaScript, TypeScript, and TSX. One pass over a flat syntax tree feeds every
//! rule, with scopes and control flow computed once before it.

mod ast;
mod constant;
mod directives;
mod fix;
mod flow;
mod guards;
mod regex;
mod rules;
mod scope;
pub mod typecheck;

use std::ops::Range;

use serde::Deserialize;
use tree_sitter::{Node, Tree};

pub use fix::apply;
pub use rules::{OPTIONAL_RULES, RULES};

use ast::{Ast, Id, K};
use flow::Flow;
use guards::Guards;
use scope::Scopes;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(try_from = "String")]
pub enum SourceType {
    #[default]
    Auto,
    Module,
}

impl TryFrom<String> for SourceType {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "auto" => Ok(Self::Auto),
            "module" => Ok(Self::Module),
            _ => Err("sourceType must be 'auto' or 'module'"),
        }
    }
}

pub struct Fix {
    /// Whether the fix keeps the behavior of the program.
    pub safe: bool,
    pub edits: Vec<(Range<usize>, String)>,
}

pub struct Finding {
    pub rule: &'static str,
    pub range: Range<usize>,
    pub message: String,
    pub fix: Option<Fix>,
}

pub(crate) fn node_builtin(name: &str) -> bool {
    matches!(
        name,
        "assert"
            | "assert/strict"
            | "async_hooks"
            | "buffer"
            | "child_process"
            | "cluster"
            | "console"
            | "constants"
            | "crypto"
            | "dgram"
            | "diagnostics_channel"
            | "dns"
            | "dns/promises"
            | "domain"
            | "events"
            | "fs"
            | "fs/promises"
            | "http"
            | "http2"
            | "https"
            | "inspector"
            | "inspector/promises"
            | "module"
            | "net"
            | "os"
            | "path"
            | "path/posix"
            | "path/win32"
            | "perf_hooks"
            | "process"
            | "punycode"
            | "querystring"
            | "readline"
            | "readline/promises"
            | "repl"
            | "stream"
            | "stream/consumers"
            | "stream/promises"
            | "stream/web"
            | "string_decoder"
            | "sys"
            | "timers"
            | "timers/promises"
            | "tls"
            | "trace_events"
            | "tty"
            | "url"
            | "util"
            | "util/types"
            | "v8"
            | "vm"
            | "wasi"
            | "worker_threads"
            | "zlib"
    )
}

pub fn supports(language: &str) -> bool {
    matches!(language, "javascript" | "typescript" | "tsx")
}

pub(crate) struct Bindings<'a> {
    pub ast: Ast<'a>,
    pub scopes: Scopes<'a>,
}

pub(crate) fn check<'a>(
    language: &str,
    source: &'a str,
    tree: Tree,
    options: &crate::lint::Options,
    report: Option<&mut crate::rules::Report>,
) -> (Vec<Finding>, Bindings<'a>) {
    let ast = Ast::new(source, tree.root_node(), report);
    drop(tree);
    let scopes = Scopes::new(&ast);
    let flow = Flow::new(&ast);
    let guards = Guards::new(&ast, &scopes, &flow);
    let is_module = matches!(options.source_type, SourceType::Module)
        || ast
            .children(0)
            .any(|statement| ast.is(statement, &[K::ImportStatement, K::ExportStatement]));
    let mut ctx = Ctx {
        ast: &ast,
        scopes: &scopes,
        flow: &flow,
        guards: &guards,
        typescript: language != "javascript",
        is_module,
        is_script: !is_module && is_script(&ast, &scopes),
        quote: ast.quote(),
        findings: Vec::new(),
    };
    rules::run(&mut ctx, options);
    let mut findings = ctx.findings;
    findings.retain(|finding| options.is_enabled(finding.rule));
    findings.sort_by_key(|finding| (finding.range.start, finding.range.end));
    (findings, Bindings { ast, scopes })
}

fn is_script(ast: &Ast, scopes: &Scopes) -> bool {
    !ast.first(0).is_some_and(|id| ast.kind(id) == K::HashBang)
        && !scopes.refs.iter().any(|reference| {
            reference.symbol.is_none()
                && matches!(ast.text(reference.id), "exports" | "module" | "require")
        })
}

/// Whether an `eslint-disable` or `oxlint-disable` comment covers a finding of a rule at a byte.
pub fn suppressions<'s>(source: &'s str, root: Node) -> impl Fn(&str, usize) -> bool + use<'s> {
    let regions = directives::regions(source, root);
    move |rule, start| regions.disables(rule, start)
}

struct Ctx<'a, 'b> {
    ast: &'b Ast<'a>,
    scopes: &'b Scopes<'a>,
    flow: &'b Flow,
    guards: &'b Guards,
    typescript: bool,
    is_module: bool,
    /// Whether other files may use the top-level names, because the file is no module or program.
    is_script: bool,
    /// The quotation mark of the strings in the file.
    quote: char,
    findings: Vec<Finding>,
}

impl<'a> Ctx<'a, '_> {
    fn report(&mut self, rule: &'static str, id: Id, message: impl Into<String>) {
        self.report_range(rule, self.ast.range(id), message, None);
    }

    fn report_fix(
        &mut self,
        rule: &'static str,
        id: Id,
        message: impl Into<String>,
        fix: Option<Fix>,
    ) {
        self.report_range(rule, self.ast.range(id), message, fix);
    }

    fn report_range(
        &mut self,
        rule: &'static str,
        range: Range<usize>,
        message: impl Into<String>,
        fix: Option<Fix>,
    ) {
        debug_assert!(
            RULES.contains(&rule) || OPTIONAL_RULES.contains(&rule),
            "{rule} is not registered"
        );
        self.findings.push(Finding {
            rule,
            range,
            message: message.into(),
            fix,
        });
    }

    /// Replaces `range`, unless that would lose a comment.
    fn replace(&self, safe: bool, range: Range<usize>, text: impl Into<String>) -> Option<Fix> {
        (!self.ast.has_comment(range.clone())).then(|| Fix {
            safe,
            edits: vec![(range, text.into())],
        })
    }

    /// Replaces what surrounds `kept` in `range`, unless that would lose a comment. The edits do not
    /// copy `kept`: the copies of nested expressions would take quadratic memory.
    fn surround(
        &self,
        safe: bool,
        range: Range<usize>,
        kept: Range<usize>,
        before: impl Into<String>,
        after: impl Into<String>,
    ) -> Option<Fix> {
        let edits = vec![
            (range.start..kept.start, before.into()),
            (kept.end..range.end, after.into()),
        ];
        let loses_comment = edits
            .iter()
            .any(|(range, _)| self.ast.has_comment(range.clone()));
        (!loses_comment).then_some(Fix { safe, edits })
    }

    /// Replaces the expression `outer` with its part `inner`, in parentheses if `outer` may bind
    /// tighter.
    fn unwrap(&self, safe: bool, outer: Id, inner: Id) -> Option<Fix> {
        let (kept, open, close) = self.operand(outer, inner);
        self.surround(safe, self.ast.range(outer), kept, open, close)
    }

    /// The range of `inner` to put in the place of the expression `outer`, and its parentheses.
    fn operand(&self, outer: Id, inner: Id) -> (Range<usize>, &'static str, &'static str) {
        let ast = self.ast;
        let ends_expression = match ast.parent_kind(outer) {
            K::Assign | K::AugAssign => ast.field_of(outer) == ast::F::Right,
            K::Pair => ast.field_of(outer) == ast::F::Value,
            kind => matches!(
                kind,
                K::Args | K::Array | K::Declarator | K::Return | K::JsxExpression
            ),
        };
        let bare = ast.peel(inner);
        let closed =
            ast.parent_kind(outer) == K::Paren || ends_expression && ast.kind(bare) != K::Sequence;
        if closed && !ast.has_comment(ast.range(inner)) {
            return (ast.range(bare), "", "");
        }
        let loose = ast.is(
            inner,
            &[
                K::Sequence,
                K::Assign,
                K::AugAssign,
                K::Ternary,
                K::Binary,
                K::Arrow,
                K::Yield,
                K::AsExpr,
                K::Satisfies,
                K::TypeAssertion,
                K::Object,
                K::Function,
                K::Generator,
                K::Class,
                K::Unary,
                K::Await,
                K::Update,
            ],
        );
        if loose && !closed {
            (ast.range(inner), "(", ")")
        } else {
            (ast.range(inner), "", "")
        }
    }

    /// Deletes a statement with the rest of its line if it has the line to itself.
    fn delete_statement(&self, safe: bool, id: Id) -> Option<Fix> {
        let ast = self.ast;
        let in_list = matches!(
            ast.parent_kind(id),
            K::Program | K::Block | K::Case | K::Default | K::ClassBody
        );
        if !in_list || ast.has_comment(ast.range(id)) {
            return None;
        }
        Some(Fix {
            safe,
            edits: vec![(whole_line(ast.src, ast.range(id)), String::new())],
        })
    }

    fn global(&self, id: Id, name: &str) -> bool {
        self.scopes.is_global(self.ast, id, name)
    }

    /// A string literal for `text`.
    fn quoted(&self, text: &str) -> String {
        let json = serde_json::to_string(text).unwrap_or_default();
        if self.quote == '"' || text.contains(['\'', '"']) {
            return json;
        }
        format!("'{}'", &json[1..json.len() - 1])
    }

    fn is_undefined(&self, id: Id) -> bool {
        self.global(id, "undefined")
    }

    /// Whether `id` is `Object.name` of the global `Object`.
    fn global_member(&self, id: Id, object: &str, name: &str) -> bool {
        self.ast.property_name(id) == Some(name)
            && self
                .ast
                .field(id, ast::F::Object)
                .is_some_and(|id| self.global(self.ast.peel(id), object))
    }
}

/// `range`, extended to its lines with their line break if nothing else is on them.
fn whole_line(source: &str, range: Range<usize>) -> Range<usize> {
    let blank = |c| matches!(c, ' ' | '\t' | '\r');
    let before = source[..range.start].trim_end_matches(blank);
    let after = source[range.end..].trim_start_matches(blank);
    if (before.is_empty() || before.ends_with('\n'))
        && (after.is_empty() || after.starts_with('\n'))
    {
        let line_break = usize::from(!after.is_empty());
        before.len()..source.len() - after.len() + line_break
    } else {
        range
    }
}
