//! Lint rules for JavaScript, TypeScript, and TSX. One pass over a flat syntax tree feeds every
//! rule, with scopes and control flow computed once before it.

mod ast;
mod constant;
mod directives;
mod fix;
mod flow;
mod regex;
mod rules;
mod scope;

use std::ops::Range;

use tree_sitter::Node;

pub use fix::apply;
pub use rules::RULES;

use ast::{Ast, F, Id, K};
use flow::Flow;
use scope::Scopes;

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

pub fn supports(language: &str) -> bool {
    matches!(language, "javascript" | "typescript" | "tsx")
}

/// The findings of the rules that `enabled` accepts, in source order.
pub fn check(
    language: &str,
    source: &str,
    root: Node,
    enabled: impl Fn(&str) -> bool,
) -> Vec<Finding> {
    let ast = Ast::new(source, root);
    let scopes = Scopes::new(&ast);
    let flow = Flow::new(&ast);
    let mut ctx = Ctx {
        ast: &ast,
        scopes: &scopes,
        flow: &flow,
        typescript: language != "javascript",
        is_script: is_script(&ast, &scopes),
        may_be_declarations: ast
            .children(0)
            .all(|statement| declares_only(&ast, statement)),
        quote: ast.quote(),
        findings: Vec::new(),
        fix_bytes: 0,
    };
    rules::run(&mut ctx);
    let mut findings = ctx.findings;
    findings.retain(|finding| enabled(finding.rule));
    findings.sort_by_key(|finding| (finding.range.start, finding.range.end));
    findings
}

fn is_script(ast: &Ast, scopes: &Scopes) -> bool {
    let is_module = ast.children(0).any(|statement| {
        ast.is(
            statement,
            &[K::ImportStatement, K::ExportStatement, K::HashBang],
        )
    });
    let is_common_js = || {
        scopes.refs.iter().any(|reference| {
            reference.symbol.is_none()
                && matches!(ast.text(reference.id), "exports" | "module" | "require")
        })
    };
    !is_module && !is_common_js()
}

fn declares_only(ast: &Ast, statement: Id) -> bool {
    let kind = ast.kind(statement);
    match kind {
        K::ExportStatement => match ast.field(statement, F::Declaration) {
            Some(declaration) => declares_only(ast, declaration),
            None => ast
                .field(statement, F::Value)
                .is_none_or(|value| ast.kind(value) == K::Ident || declares_only(ast, value)),
        },
        K::Class | K::ClassDecl | K::AbstractClassDecl => {
            ast.field(statement, F::Body).is_some_and(|body| {
                ast.children(body).all(|member| {
                    let implemented = [F::Body, F::Value]
                        .iter()
                        .any(|&field| ast.field(member, field).is_some());
                    !implemented && ast.kind(member) != K::StaticBlock
                })
            })
        }
        _ => matches!(
            kind,
            K::Ambient
                | K::Empty
                | K::FunctionSig
                | K::ImportStatement
                | K::Interface
                | K::TypeAlias
        ),
    }
}

/// Whether an `eslint-disable` or `oxlint-disable` comment covers a finding of a rule at a byte.
pub fn suppressions(source: &str, root: Node) -> impl Fn(&str, usize) -> bool {
    let regions = directives::regions(source, root);
    move |rule, start| regions.disables(rule, start)
}

struct Ctx<'a, 'b> {
    ast: &'b Ast<'a>,
    scopes: &'b Scopes<'a>,
    flow: &'b Flow,
    typescript: bool,
    /// Whether other files may use the top-level names, because the file is no module or program.
    is_script: bool,
    /// Whether the file has nothing that a TypeScript declaration file cannot hold.
    may_be_declarations: bool,
    /// The quotation mark of the strings in the file.
    quote: char,
    findings: Vec<Finding>,
    /// The size of the fixes in `findings`, at most the limit.
    fix_bytes: usize,
}

/// How large the fixes of a file may be in relation to it. Fixes of nested expressions each hold a
/// copy of the inner ones, which would exhaust the memory. The next round finds those left out.
const MAX_FIX_RATIO: usize = 8;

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
        debug_assert!(RULES.contains(&rule), "{rule} is not registered");
        let limit = MAX_FIX_RATIO.saturating_mul(self.ast.src.len().max(1000));
        let fix = fix.filter(|fix| {
            let size: usize = fix.edits.iter().map(|(_, text)| text.len()).sum();
            let fits = size <= limit - self.fix_bytes;
            self.fix_bytes += if fits { size } else { 0 };
            fits
        });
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

    /// Replaces the expression `outer` with its part `inner`, in parentheses if `outer` may bind
    /// tighter.
    fn unwrap(&self, safe: bool, outer: Id, inner: Id) -> Option<Fix> {
        let range = self.ast.range(outer);
        let kept = self.ast.range(inner);
        if self.ast.has_comment(range.start..kept.start)
            || self.ast.has_comment(kept.end..range.end)
        {
            return None;
        }
        Some(Fix {
            safe,
            edits: vec![(range, self.operand(outer, inner))],
        })
    }

    /// The text of `inner` to put in the place of the expression `outer`.
    fn operand(&self, outer: Id, inner: Id) -> String {
        use ast::K;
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
            return ast.text(bare).to_owned();
        }
        let text = ast.text(inner);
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
            format!("({text})")
        } else {
            text.to_owned()
        }
    }

    /// Deletes a statement with the rest of its line if it has the line to itself.
    fn delete_statement(&self, safe: bool, id: Id) -> Option<Fix> {
        use ast::K;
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
