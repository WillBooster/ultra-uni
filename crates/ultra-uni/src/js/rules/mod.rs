mod bindings;
mod calls;
mod classes;
mod comparisons;
mod conditions;
mod control;
mod expressions;
mod literals;
mod objects;
mod patterns;
mod reads;
mod recursion;
mod spread;
mod style;
mod typescript;
mod unused;

use super::Ctx;
use super::ast::{Id, K};
pub(super) use objects::{property_key, static_key};
pub use style::OPTIONAL_RULES;

pub const RULES: &[&str] = &[
    "constructor-super",
    "for-direction",
    "getter-return",
    "no-async-promise-executor",
    "no-caller",
    "no-class-assign",
    "no-compare-neg-zero",
    "no-cond-assign",
    "no-const-assign",
    "no-constant-binary-expression",
    "no-constant-condition",
    "no-control-regex",
    "no-debugger",
    "no-delete-var",
    "no-dupe-class-members",
    "no-dupe-else-if",
    "no-dupe-keys",
    "no-duplicate-case",
    "no-empty-character-class",
    "no-empty-pattern",
    "no-empty-static-block",
    "no-eval",
    "no-extra-boolean-cast",
    "no-func-assign",
    "no-global-assign",
    "no-import-assign",
    "no-invalid-regexp",
    "no-irregular-whitespace",
    "no-loss-of-precision",
    "no-misleading-character-class",
    "no-new-native-nonconstructor",
    "no-nonoctal-decimal-escape",
    "no-obj-calls",
    "no-self-assign",
    "no-self-compare",
    "no-setter-return",
    "no-shadow-restricted-names",
    "no-sparse-arrays",
    "no-this-before-super",
    "no-unassigned-vars",
    "no-unreachable",
    "no-unsafe-finally",
    "no-unsafe-negation",
    "no-unsafe-optional-chaining",
    "no-unused-expressions",
    "no-unused-labels",
    "no-unused-private-class-members",
    "no-unused-vars",
    "no-useless-backreference",
    "no-useless-catch",
    "no-useless-escape",
    "no-useless-rename",
    "no-with",
    "use-isnan",
    "valid-typeof",
    "oxc/bad-array-method-on-arguments",
    "oxc/bad-char-at-comparison",
    "oxc/bad-comparison-sequence",
    "oxc/bad-match-all-arg",
    "oxc/bad-min-max-func",
    "oxc/bad-object-literal-comparison",
    "oxc/bad-replace-all-arg",
    "oxc/const-comparisons",
    "oxc/double-comparisons",
    "oxc/missing-throw",
    "oxc/number-arg-out-of-range",
    "oxc/only-used-in-recursion",
    "oxc/uninvoked-array-callback",
    "typescript/no-extra-non-null-assertion",
    "typescript/no-misused-new",
    "typescript/no-non-null-asserted-optional-chain",
    "typescript/no-this-alias",
    "typescript/no-unnecessary-parameter-property-assignment",
    "typescript/no-wrapper-object-types",
    "typescript/prefer-as-const",
    "typescript/prefer-namespace-keyword",
    "unicorn/no-await-in-promise-methods",
    "unicorn/no-empty-file",
    "unicorn/no-invalid-fetch-options",
    "unicorn/no-invalid-remove-event-listener",
    "unicorn/no-single-promise-in-promise-methods",
    "unicorn/no-unnecessary-await",
    "unicorn/no-useless-fallback-in-spread",
    "unicorn/no-useless-length-check",
    "unicorn/no-useless-spread",
    "unicorn/prefer-set-size",
    "unicorn/prefer-string-starts-ends-with",
];

pub fn run(ctx: &mut Ctx, options: &crate::lint::Options) {
    bindings::check(ctx);
    unused::check(ctx);
    recursion::check(ctx);
    classes::unused_private_members(ctx);
    literals::check_whitespace(ctx);
    let mut style = style::Selection::new(options, ctx.ast);
    style.iter().for_each(|style| style.check_file(ctx));
    for id in 0..ctx.ast.nodes.len() {
        if let Some(style) = &mut style {
            style.check(ctx, id);
        }
        match ctx.ast.kind(id) {
            K::Other | K::Ident | K::PropId => {}
            K::Object => objects::object(ctx, id),
            K::Array => objects::array(ctx, id),
            K::Str | K::Template => literals::string(ctx, id),
            K::Number => literals::number(ctx, id),
            K::Regex => patterns::literal(ctx, id, style.as_ref()),
            K::Await => calls::await_expression(ctx, id),
            K::Spread => {
                expressions::optional_chain(ctx, id);
                spread::check(ctx, id);
            }
            kind => check_expression(ctx, id, kind),
        }
    }
}

fn check_expression(ctx: &mut Ctx, id: Id, kind: K) {
    match kind {
        K::Binary => {
            comparisons::binary(ctx, id);
            conditions::binary(ctx, id);
            expressions::negation(ctx, id);
            calls::length_check(ctx, id);
        }
        K::Unary => {
            conditions::boolean_cast(ctx, id);
            expressions::unary(ctx, id);
        }
        K::Call | K::New => {
            if kind == K::Call {
                calls::call(ctx, id);
                conditions::boolean_cast(ctx, id);
            } else {
                calls::new(ctx, id);
            }
            patterns::constructor(ctx, id);
            expressions::optional_chain(ctx, id);
        }
        K::Member | K::Subscript => {
            expressions::member(ctx, id);
            expressions::optional_chain(ctx, id);
        }
        K::AugAssign => expressions::assignment(ctx, id),
        K::Assign => {
            expressions::assignment(ctx, id);
            typescript::parameter_property(ctx, id);
            expressions::optional_chain(ctx, id);
        }
        _ => check_statement(ctx, id, kind),
    }
}

fn check_statement(ctx: &mut Ctx, id: Id, kind: K) {
    match kind {
        K::If => {
            conditions::condition(ctx, id);
            control::duplicate_condition(ctx, id);
        }
        K::For => {
            conditions::condition(ctx, id);
            control::direction(ctx, id);
        }
        K::Ternary | K::While | K::Do => conditions::condition(ctx, id),
        K::Switch => control::switch(ctx, id),
        K::ExpressionStatement => {
            expressions::statement(ctx, id);
            calls::missing_throw(ctx, id);
        }
        K::Program | K::Block | K::Case | K::Default => control::statements(ctx, id),
        K::Try => control::try_statement(ctx, id),
        K::Return | K::Throw | K::Break | K::Continue => control::jump(ctx, id),
        K::Labeled => unused::label(ctx, id),
        K::With | K::Debugger => control::discouraged(ctx, id),
        _ => check_declaration(ctx, id, kind),
    }
}

fn check_declaration(ctx: &mut Ctx, id: Id, kind: K) {
    match kind {
        K::Function | K::Generator | K::FunctionDecl | K::GeneratorDecl | K::Arrow | K::Method => {
            control::function(ctx, id);
        }
        K::ObjectPattern | K::ArrayPattern => objects::pattern(ctx, id),
        K::PairPattern | K::ImportSpecifier | K::ExportSpecifier => {
            objects::rename(ctx, id);
        }
        K::ClassBody => classes::body(ctx, id),
        K::StaticBlock => classes::static_block(ctx, id),
        K::Declarator | K::ForIn | K::ClassHeritage => {
            expressions::optional_chain(ctx, id);
        }
        K::NonNull => typescript::non_null(ctx, id),
        K::Interface => typescript::interface(ctx, id),
        K::TypeId => typescript::wrapper_type(ctx, id),
        K::AsExpr | K::TypeAssertion => typescript::literal_assertion(ctx, id),
        K::Module => typescript::namespace_keyword(ctx, id),
        _ => {}
    }
}
