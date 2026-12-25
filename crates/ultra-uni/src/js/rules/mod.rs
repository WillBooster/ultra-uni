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
mod recursion;
mod spread;
mod typescript;
mod unused;

use super::Ctx;
use super::ast::K;

/// Every rule, by the name that ESLint, typescript-eslint, eslint-plugin-unicorn, or oxlint gives it.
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
    "no-ex-assign",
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
    "require-yield",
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
    "oxc/erasing-op",
    "oxc/missing-throw",
    "oxc/number-arg-out-of-range",
    "oxc/only-used-in-recursion",
    "oxc/uninvoked-array-callback",
    "typescript/no-duplicate-enum-values",
    "typescript/no-extra-non-null-assertion",
    "typescript/no-misused-new",
    "typescript/no-non-null-asserted-optional-chain",
    "typescript/no-this-alias",
    "typescript/no-unnecessary-parameter-property-assignment",
    "typescript/no-unsafe-declaration-merging",
    "typescript/no-useless-empty-export",
    "typescript/no-wrapper-object-types",
    "typescript/prefer-as-const",
    "typescript/prefer-namespace-keyword",
    "unicorn/no-await-in-promise-methods",
    "unicorn/no-empty-file",
    "unicorn/no-invalid-fetch-options",
    "unicorn/no-invalid-remove-event-listener",
    "unicorn/no-single-promise-in-promise-methods",
    "unicorn/no-thenable",
    "unicorn/no-unnecessary-await",
    "unicorn/no-useless-fallback-in-spread",
    "unicorn/no-useless-length-check",
    "unicorn/no-useless-spread",
    "unicorn/prefer-set-size",
    "unicorn/prefer-string-starts-ends-with",
];

/// Rules that conclude something from the absence of code, which a syntax error may hide.
pub const NEEDS_WHOLE_FILE: &[&str] = &[
    "constructor-super",
    "getter-return",
    "no-shadow-restricted-names",
    "no-unassigned-vars",
    "no-unreachable",
    "no-unused-expressions",
    "no-unused-labels",
    "no-unused-private-class-members",
    "no-unused-vars",
    "oxc/only-used-in-recursion",
    "require-yield",
    "typescript/no-this-alias",
    "typescript/no-useless-empty-export",
    "unicorn/no-empty-file",
];

pub fn run(ctx: &mut Ctx) {
    bindings::check(ctx);
    unused::check(ctx);
    recursion::check(ctx);
    literals::check_whitespace(ctx);
    for id in 0..ctx.ast.nodes.len() {
        if ctx.ast.nodes[id].broken {
            continue;
        }
        match ctx.ast.kind(id) {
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
            K::Call => {
                calls::call(ctx, id);
                conditions::boolean_cast(ctx, id);
                patterns::constructor(ctx, id);
                expressions::optional_chain(ctx, id);
            }
            K::New => {
                calls::new(ctx, id);
                patterns::constructor(ctx, id);
                expressions::optional_chain(ctx, id);
            }
            K::Member | K::Subscript => {
                expressions::member(ctx, id);
                expressions::optional_chain(ctx, id);
            }
            K::Assign | K::AugAssign => {
                expressions::assignment(ctx, id);
                typescript::parameter_property(ctx, id);
                expressions::optional_chain(ctx, id);
            }
            K::If | K::Ternary | K::While | K::Do | K::For => {
                conditions::condition(ctx, id);
                control::branch(ctx, id);
            }
            K::Switch => control::switch(ctx, id),
            K::Declarator | K::ForIn | K::Spread => {
                expressions::optional_chain(ctx, id);
                spread::check(ctx, id);
            }
            K::ExpressionStatement => {
                expressions::statement(ctx, id);
                calls::missing_throw(ctx, id);
            }
            K::Program | K::Block | K::Case | K::Default => control::statements(ctx, id),
            K::Try => control::try_statement(ctx, id),
            K::Return | K::Throw | K::Break | K::Continue => control::jump(ctx, id),
            K::Labeled => unused::label(ctx, id),
            K::With | K::Debugger => control::discouraged(ctx, id),
            K::Function
            | K::Generator
            | K::FunctionDecl
            | K::GeneratorDecl
            | K::Arrow
            | K::Method => {
                control::function(ctx, id);
            }
            K::Object => objects::object(ctx, id),
            K::Array => objects::array(ctx, id),
            K::ObjectPattern | K::ArrayPattern => objects::pattern(ctx, id),
            K::Pair | K::PairPattern | K::ImportSpecifier | K::ExportSpecifier => {
                objects::rename(ctx, id);
            }
            K::ClassBody => classes::body(ctx, id),
            K::StaticBlock => classes::static_block(ctx, id),
            K::ClassHeritage => expressions::optional_chain(ctx, id),
            K::Await => calls::await_expression(ctx, id),
            K::Str | K::Template => literals::string(ctx, id),
            K::Number => literals::number(ctx, id),
            K::Regex => patterns::literal(ctx, id),
            K::NonNull
            | K::Enum
            | K::Interface
            | K::ExportStatement
            | K::TypeId
            | K::AsExpr
            | K::TypeAssertion
            | K::Module => typescript::check(ctx, id),
            _ => {}
        }
    }
}
