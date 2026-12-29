mod at;
mod branches;
mod jsx;
mod methods;
mod names;
mod returns;
mod scoping;
mod shape;
mod text;
mod values;

use super::super::ast::{Ast, F, Id, K};
use super::super::{Ctx, Fix};
use super::objects::static_key;

macro_rules! optional_rules {
    ($($field:ident $name:ident $rule:literal,)*) => {
        $(const $name: &str = $rule;)*
        pub const OPTIONAL_RULES: &[&str] = &[$($name,)*];

        #[derive(Default)]
        pub struct Selection {
            $($field: bool,)*
        }

        impl Selection {
            pub fn new(options: &crate::lint::Options) -> Option<Self> {
                let mut selection = Self::default();
                for rule in options.requested_rules() {
                    match rule {
                        $($name => selection.$field = true,)*
                        _ => {}
                    }
                }
                ($(selection.$field ||)* false).then_some(selection)
            }
        }
    };
}

optional_rules! {
    equality EQUALITY "eqeqeq",
    shorthand SHORTHAND "object-shorthand",
    alt ALT "jsx-a11y/alt-text",
    anchor ANCHOR "jsx-a11y/anchor-has-content",
    heading HEADING "jsx-a11y/heading-has-content",
    lang LANG "jsx-a11y/html-has-lang",
    title TITLE "jsx-a11y/iframe-has-title",
    redundant_alt REDUNDANT_ALT "jsx-a11y/img-redundant-alt",
    caption CAPTION "jsx-a11y/media-has-caption",
    mouse MOUSE "jsx-a11y/mouse-events-have-key-events",
    access_key ACCESS_KEY "jsx-a11y/no-access-key",
    autofocus AUTOFOCUS "jsx-a11y/no-autofocus",
    distracting DISTRACTING "jsx-a11y/no-distracting-elements",
    scope SCOPE "jsx-a11y/scope",
    tab_index TAB_INDEX "jsx-a11y/tabindex-no-positive",
    key KEY "react/jsx-key",
    comment COMMENT "react/jsx-no-comment-textnodes",
    undef UNDEF "react/jsx-no-undef",
    children CHILDREN "react/no-children-prop",
    danger DANGER "react/no-danger-with-children",
    string_ref STRING_REF "react/no-string-refs",
    interfaces INTERFACES "typescript/consistent-type-definitions",
    any ANY "typescript/no-explicit-any",
    for_each FOR_EACH "unicorn/no-array-for-each",
    reverse REVERSE "unicorn/no-array-reverse",
    sort SORT "unicorn/no-array-sort",
    flat FLAT "unicorn/no-unnecessary-array-flat-depth",
    end END "unicorn/no-unnecessary-slice-end",
    protocol PROTOCOL "unicorn/prefer-node-protocol",
    numbers NUMBERS "unicorn/prefer-number-properties",
    slice SLICE "unicorn/prefer-string-slice",
    trim TRIM "unicorn/prefer-string-trim-start-end",
    join JOIN "unicorn/require-array-join-separator",
    digits DIGITS "unicorn/require-number-to-fixed-digits-argument",
    throw THROW "unicorn/throw-new-error",
    param_names PARAM_NAMES "promise/param-names",
    type_imports TYPE_IMPORTS "typescript/consistent-type-imports",
    return_type RETURN_TYPE "typescript/explicit-function-return-type",
    catch_name CATCH_NAME "unicorn/catch-error-name",
    index_check INDEX_CHECK "unicorn/consistent-existence-index-check",
    scoping SCOPING "unicorn/consistent-function-scoping",
    escapes ESCAPES "unicorn/escape-case",
    length LENGTH "unicorn/explicit-length-check",
    new NEW "unicorn/new-for-builtins",
    this_argument THIS_ARGUMENT "unicorn/no-array-method-this-argument",
    reduce REDUCE "unicorn/no-array-reduce",
    await_member AWAIT_MEMBER "unicorn/no-await-expression-member",
    hex HEX "unicorn/no-hex-escape",
    lonely LONELY "unicorn/no-lonely-if",
    null NULL "unicorn/no-null",
    object_default OBJECT_DEFAULT "unicorn/no-object-as-default-parameter",
    undefined UNDEFINED "unicorn/no-useless-undefined",
    separators SEPARATORS "unicorn/numeric-separators-style",
    at AT "unicorn/prefer-at",
    code_point CODE_POINT "unicorn/prefer-code-point",
    append APPEND "unicorn/prefer-dom-node-append",
    global_this GLOBAL_THIS "unicorn/prefer-global-this",
    optional_catch OPTIONAL_CATCH "unicorn/prefer-optional-catch-binding",
    query QUERY "unicorn/prefer-query-selector",
    spread SPREAD "unicorn/prefer-spread",
    raw RAW "unicorn/prefer-string-raw",
    replace_all REPLACE_ALL "unicorn/prefer-string-replace-all",
    clone CLONE "unicorn/prefer-structured-clone",
    ternary TERNARY "unicorn/prefer-ternary",
    top_level TOP_LEVEL "unicorn/prefer-top-level-await",
    type_error TYPE_ERROR "unicorn/prefer-type-error",
    braces BRACES "unicorn/switch-case-braces",
    encoding ENCODING "unicorn/text-encoding-identifier-case",
}

impl Selection {
    pub fn check_file(&self, ctx: &mut Ctx) {
        if self.catch_name {
            names::caught_errors(ctx);
        }
        if self.optional_catch {
            names::unused_catch_bindings(ctx);
        }
        if self.type_imports {
            names::type_imports(ctx);
        }
        if self.scoping {
            scoping::check(ctx);
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of syntax
    pub fn check(&self, ctx: &mut Ctx, id: Id) {
        match ctx.ast.kind(id) {
            K::Binary => {
                if self.equality {
                    equality(ctx, id);
                }
                self.value(ctx, id);
            }
            K::Pair if self.shorthand => shorthand(ctx, id),
            K::JsxOpening | K::JsxSelfClosing => self.jsx(ctx, id),
            K::JsxText => {
                if self.comment {
                    jsx::comment(ctx, id);
                }
                self.text(ctx, id);
            }
            K::Str => {
                if self.protocol {
                    protocol(ctx, id);
                }
                self.text(ctx, id);
            }
            K::Number | K::Template | K::Regex => self.text(ctx, id),
            K::Call => {
                self.call(ctx, id);
                self.invocation(ctx, id);
                if self.top_level {
                    branches::top_level_promise(ctx, id);
                }
            }
            K::New => self.construction(ctx, id),
            K::Ident => {
                if self.numbers && ctx.global(id, "NaN") {
                    number(ctx, id, "NaN");
                }
                self.value(ctx, id);
            }
            K::Member | K::Subscript => {
                self.member(ctx, id);
                self.value(ctx, id);
            }
            K::Null | K::Await | K::ShorthandProp => self.value(ctx, id),
            K::If | K::Case | K::Default | K::Throw => self.branch(ctx, id),
            kind => self.check_declaration(ctx, id, kind),
        }
    }

    fn check_declaration(&self, ctx: &mut Ctx, id: Id, kind: K) {
        match kind {
            K::TypeAlias if self.interfaces => interface(ctx, id),
            K::Primitive if self.any && ctx.ast.text(id) == "any" => {
                ctx.report(ANY, id, "Specify a type or use `unknown` instead of `any`");
            }
            K::ImportType if self.type_imports && ctx.typescript => ctx.report(
                TYPE_IMPORTS,
                id,
                "Import the type at the top of the file with `import type`",
            ),
            K::MethodSig | K::AbstractMethodSig if self.return_type => returns::check(ctx, id),
            K::Params if self.undefined => values::parameter_defaults(ctx, id),
            _ if ctx.ast.is_function(id) => {
                if self.return_type {
                    returns::check(ctx, id);
                }
                self.value(ctx, id);
            }
            _ => {}
        }
    }

    fn call(&self, ctx: &mut Ctx, id: Id) {
        let ast = ctx.ast;
        let (Some(callee), Some(args)) = (ast.field(id, F::Function), ast.field(id, F::Arguments))
        else {
            return;
        };
        if ast.kind(args) != K::Args {
            return;
        }
        if self.throw {
            error_constructor(ctx, id, callee);
        }
        if self.numbers
            && ast.kind(callee) == K::Ident
            && numeric_function(ast.text(callee))
            && ctx.scopes.is_unresolved(callee)
        {
            number(ctx, callee, ast.text(callee));
        }
        if ast.kind(callee) == K::Member {
            self.method(ctx, id, callee, args);
        }
    }

    fn method(&self, ctx: &mut Ctx, id: Id, callee: Id, args: Id) {
        let ast = ctx.ast;
        let (Some(prop), Some(object)) =
            (ast.field(callee, F::Property), ast.field(callee, F::Object))
        else {
            return;
        };
        let name = ast.text(prop);
        if self.for_each && name == "forEach" && !iteration_helper(ast, object) {
            ctx.report(FOR_EACH, prop, "Prefer a `for…of` loop to `forEach`");
        }
        if ast.field(id, F::OptionalChain).is_some() {
            return;
        }
        match name {
            "sort" if self.sort && accepts_comparator(ast, args) => {
                mutation(ctx, id, prop, SORT, "toSorted")
            }
            "reverse" if self.reverse => mutation(ctx, id, prop, REVERSE, "toReversed"),
            "slice" if self.end => slice_end(ctx, object, args),
            "flat" if self.flat => flat(ctx, prop, args),
            "substr" | "substring" if self.slice => slice(ctx, prop, args),
            _ if self.numbers && numeric_function(name) && ctx.global(object, "globalThis") => {
                number(ctx, callee, name);
            }
            _ if ast.first(args).is_none() => self.empty_call(ctx, prop, args),
            _ => {}
        }
    }

    fn empty_call(&self, ctx: &mut Ctx, prop: Id, args: Id) {
        let ast = ctx.ast;
        let name = ast.text(prop);
        let (rule, argument, message) = match name {
            "trimLeft" | "trimRight" if self.trim => {
                let value = if name == "trimLeft" {
                    "trimStart"
                } else {
                    "trimEnd"
                };
                let fix = ctx.replace(false, ast.range(prop), value);
                ctx.report_fix(TRIM, prop, format!("Prefer `{value}` to `{name}`"), fix);
                return;
            }
            "join" if self.join => (JOIN, ctx.quoted(","), "Specify a separator for `join`"),
            "toFixed" if self.digits => (
                DIGITS,
                "0".into(),
                "Specify the number of digits for `toFixed`",
            ),
            _ => return,
        };
        let at = ast.range(args).start + 1;
        let fix = ctx.replace(false, at..at, argument);
        ctx.report_fix(rule, args, message, fix);
    }
}

fn equality(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(operator) = ast.field(id, F::Operator) else {
        return;
    };
    let strict = match ast.text(operator) {
        "==" => "===",
        "!=" => "!==",
        _ => return,
    };
    let (Some(left), Some(right)) = (ast.field(id, F::Left), ast.field(id, F::Right)) else {
        return;
    };
    let safe = primitive(ast, left).is_some_and(|kind| Some(kind) == primitive(ast, right));
    let fix = ctx.replace(safe, ast.range(operator), strict);
    ctx.report_fix(
        EQUALITY,
        operator,
        format!("Use `{strict}` to compare without coercion"),
        fix,
    );
}

fn primitive(ast: &Ast, value: Id) -> Option<K> {
    let value = ast.peel(value);
    match ast.kind(value) {
        K::Unary if ast.operator(value) == "typeof" => Some(K::Str),
        K::True | K::False => Some(K::True),
        K::Number if ast.text(value).ends_with('n') => None,
        kind @ (K::Number | K::Str | K::Null) => Some(kind),
        _ => None,
    }
}

fn shorthand(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(key), Some(value)) = (ast.field(id, F::Key), ast.field(id, F::Value)) else {
        return;
    };
    let inner = ast.peel(value);
    if ast.kind(key) == K::Computed {
        return;
    }
    let Some(name) = static_key(ast, key).filter(|name| name != "__proto__") else {
        return;
    };
    if ast.is_ident(inner, &name) {
        let fix = ctx.replace(true, ast.range(id), name);
        ctx.report_fix(SHORTHAND, key, "Use property shorthand", fix);
    } else if ast.is(inner, &[K::Function, K::Generator]) && ast.field(inner, F::Name).is_none() {
        let fix = (inner == value)
            .then(|| method_fix(ctx, key, inner))
            .flatten();
        ctx.report_fix(SHORTHAND, inner, "Use method shorthand", fix);
    }
}

fn method_fix(ctx: &Ctx, key: Id, function: Id) -> Option<Fix> {
    let ast = ctx.ast;
    let params = ast
        .children(function)
        .find(|&child| ast.is(child, &[K::TypeParams, K::Params]))?;
    let prefix = if ast.token(function, "async").is_some() {
        "async "
    } else {
        ""
    };
    let star = if ast.kind(function) == K::Generator {
        "*"
    } else {
        ""
    };
    ctx.replace(
        false,
        ast.range(key).start..ast.range(params).start,
        format!("{prefix}{star}{}", ast.text(key)),
    )
}

fn interface(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(mut body), Some(keyword), Some(equal)) = (
        ast.field(id, F::Value),
        ast.token(id, "type"),
        ast.token(id, "="),
    ) else {
        return;
    };
    while ast.kind(body) == K::ParenthesizedType {
        let Some(child) = ast.first(body) else {
            return;
        };
        body = child;
    }
    if ast.kind(body) != K::ObjectType
        || ast.children(body).any(|child| {
            ast.kind(child) == K::IndexSig
                && ast
                    .children(child)
                    .any(|part| ast.kind(part) == K::MappedClause)
        })
    {
        return;
    }
    let start = ast
        .previous(equal)
        .map_or(ast.range(equal).start, |before| ast.range(before).end);
    let fix = ctx
        .surround(false, start..ast.range(id).end, ast.range(body), " ", "")
        .map(|mut fix| {
            fix.edits.push((ast.range(keyword), "interface".into()));
            fix
        });
    ctx.report_fix(
        INTERFACES,
        keyword,
        "Use an interface for this object type",
        fix,
    );
}

fn protocol(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(parent) = ast.parent(id) else {
        return;
    };
    let module = match ast.kind(parent) {
        K::ImportStatement | K::ExportStatement | K::ImportRequire | K::ImportType => {
            ast.field_of(id) == F::Source
        }
        K::Args if ast.first(parent) == Some(id) => ast
            .parent(parent)
            .and_then(|call| ast.callee(call))
            .is_some_and(|callee| {
                ctx.global(callee, "require")
                    || ast.text(callee) == "import"
                    || ctx.global_member(callee, "process", "getBuiltinModule")
            }),
        _ => false,
    };
    if !module || !ast.plain_string(id).is_some_and(builtin) {
        return;
    }
    let at = ast.range(id).start + 1;
    let fix = ctx.replace(false, at..at, "node:");
    ctx.report_fix(
        PROTOCOL,
        id,
        "Use the `node:` prefix for built-in modules",
        fix,
    );
}

fn builtin(name: &str) -> bool {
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

fn numeric_function(name: &str) -> bool {
    matches!(name, "parseInt" | "parseFloat" | "isNaN" | "isFinite")
}

fn number(ctx: &mut Ctx, id: Id, name: &str) {
    let target = format!("Number.{name}");
    let fix = ctx.replace(false, ctx.ast.range(id), &target);
    ctx.report_fix(
        NUMBERS,
        id,
        format!("Use `{target}` instead of the global `{name}`"),
        fix,
    );
}

fn iteration_helper(ast: &Ast, object: Id) -> bool {
    let object = ast.peel_types(object);
    ast.is_ident(object, "Children")
        || ast.is_ident(object, "pIteration")
        || member_of(ast, object, "React", "Children")
}

fn error_constructor(ctx: &mut Ctx, call: Id, callee: Id) {
    let ast = ctx.ast;
    let name = match ast.kind(callee) {
        K::Ident => ast.text(callee),
        K::Member => ast.property_name(callee).unwrap_or(""),
        _ => return,
    };
    if name.ends_with("Error")
        && name.starts_with(char::is_uppercase)
        && !member_of(ast, callee, "Data", "TaggedError")
        && ast.field_of(ast.unpeel(call)) != F::Function
    {
        let at = ast.range(callee).start;
        let fix = (ast.field(call, F::OptionalChain).is_none()
            && ast.field(callee, F::OptionalChain).is_none())
        .then(|| ctx.replace(false, at..at, "new "))
        .flatten();
        ctx.report_fix(THROW, callee, "Use `new` when constructing an error", fix);
    }
}

fn member_of(ast: &Ast, member: Id, owner: &str, name: &str) -> bool {
    ast.property_name(member) == Some(name)
        && ast
            .field(member, F::Object)
            .is_some_and(|id| ast.is_ident(ast.peel_types(id), owner))
}

fn accepts_comparator(ast: &Ast, args: Id) -> bool {
    let mut arguments = ast.children(args);
    let Some(first) = arguments.next() else {
        return true;
    };
    arguments.next().is_none()
        && !ast.is(
            ast.peel_types(first),
            &[
                K::Object,
                K::Array,
                K::Str,
                K::Number,
                K::Template,
                K::True,
                K::False,
                K::Null,
                K::Regex,
            ],
        )
}

fn mutation(ctx: &mut Ctx, call: Id, prop: Id, rule: &'static str, method: &str) {
    let ast = ctx.ast;
    if ast.parent_kind(ast.unpeel(call)) == K::ExpressionStatement {
        return;
    }
    let fix = ctx.replace(false, ast.range(prop), method);
    ctx.report_fix(
        rule,
        prop,
        format!("Use `{method}` to avoid changing the original array"),
        fix,
    );
}

fn flat(ctx: &mut Ctx, prop: Id, args: Id) {
    let ast = ctx.ast;
    let mut values = ast.children(args);
    let Some(depth) = values.next() else {
        return;
    };
    if values.next().is_none()
        && ast.kind(depth) == K::Number
        && ast.signed_number(depth) == Some(1.0)
    {
        let fix = ctx.replace(false, ast.range(args), "()");
        ctx.report_fix(FLAT, prop, "Remove the default depth of 1", fix);
    }
}

fn slice_end(ctx: &mut Ctx, object: Id, args: Id) {
    let ast = ctx.ast;
    let mut values = ast.children(args);
    let (Some(start), Some(end), None) = (values.next(), values.next(), values.next()) else {
        return;
    };
    if ast.kind(start) == K::Spread || ast.property_name(end) != Some("length") {
        return;
    }
    if ast
        .field(end, F::Object)
        .is_some_and(|receiver| ast.same(receiver, object))
    {
        let fix = ctx.replace(false, ast.range(start).end..ast.range(end).end, "");
        ctx.report_fix(
            END,
            end,
            "Omit the end index to slice through the last element",
            fix,
        );
    }
}

fn slice(ctx: &mut Ctx, prop: Id, args: Id) {
    let ast = ctx.ast;
    let mut values = ast.children(args);
    let start = values.next();
    let replace = values.next().is_none()
        && start.is_none_or(|id| ast.signed_number(id).is_some_and(|n| n >= 0.0));
    let fix = replace
        .then(|| ctx.replace(false, ast.range(prop), "slice"))
        .flatten();
    ctx.report_fix(SLICE, prop, "Prefer `slice` for substring extraction", fix);
}

#[cfg(test)]
mod tests {
    use crate::{lint, parse};
    use serde_json::json;

    #[test]
    fn leaves_query_sort_specifications_alone() {
        let source = include_str!("../../../../../test/fixtures/oss/librechat-message.ts");
        assert_no_findings(
            "typescript",
            source,
            super::SORT,
            &[2989, 3006, 5161, 5162, 5166, 5309, 5336, 5740],
        );
    }

    #[test]
    fn keeps_functions_that_capture_local_jsx_components_in_scope() {
        let source = include_str!("../../../../../test/fixtures/oss/scira-page.tsx");
        assert_no_findings("tsx", source, super::SCOPING, &[1281, 1331]);
    }

    fn assert_no_findings(language: &str, source: &str, rule: &str, lines: &[u32]) {
        let diagnostics = findings(language, source, rule);
        assert!(!diagnostics.iter().any(|d| lines.contains(&d.start.line)));
    }

    #[test]
    fn requires_return_types_on_overloads_and_abstract_methods() {
        let source = include_str!("../../../../../test/fixtures/oss/nest-http-adapter.ts");
        let diagnostics = findings("typescript", source, super::RETURN_TYPE);
        for line in [122, 123, 542] {
            assert!(diagnostics.iter().any(|d| d.start.line == line));
        }
    }

    #[test]
    fn leaves_asserted_assignment_targets_indexed() {
        let source = include_str!("../../../../../test/fixtures/oss/mermaid-layered.ts");
        assert_no_findings("typescript", source, super::AT, &[1671, 1672]);
    }

    #[test]
    fn avoids_array_edits_on_typed_arrays_and_array_like_objects() {
        let typed = include_str!("../../../../../test/fixtures/oss/babylon-liteTranscoder.ts");
        let nodes = include_str!("../../../../../test/fixtures/oss/angularjs-Angular.js");
        for (language, source, rule, line) in [
            ("typescript", typed, super::SPREAD, 75),
            ("javascript", nodes, super::AT, 2039),
        ] {
            let diagnostics = findings(language, source, rule);
            assert!(
                !diagnostics
                    .iter()
                    .any(|d| d.start.line == line && d.fix.is_some())
            );
        }
    }

    #[test]
    fn explains_when_a_builtin_substitution_changes_the_result() {
        let append = include_str!("../../../../../test/fixtures/oss/jquery-selector-append.js");
        let query = include_str!("../../../../../test/fixtures/oss/jquery-selector.js");
        let units = include_str!("../../../../../test/fixtures/oss/zod-util.ts");
        let json = include_str!("../../../../../test/fixtures/oss/zod-from-json-schema.ts");
        for (language, source, rule, line, condition) in [
            (
                "javascript",
                append,
                super::APPEND,
                548,
                "reference to the child",
            ),
            (
                "javascript",
                append,
                super::APPEND,
                705,
                "reference to the child",
            ),
            ("javascript", query, super::QUERY, 416, "live collection"),
            (
                "typescript",
                units,
                super::CODE_POINT,
                1010,
                "UTF-16 code units",
            ),
            ("typescript", json, super::CLONE, 926, "JSON normalization"),
        ] {
            let diagnostics = findings(language, source, rule);
            let call = diagnostics.iter().find(|d| d.start.line == line).unwrap();
            assert!(call.message.contains(condition), "{}", call.message);
        }
    }

    #[test]
    fn preserves_the_numeric_result_of_logical_expressions() {
        let source = include_str!("../../../../../test/fixtures/oss/angularjs-Angular.js");
        let diagnostics = findings("javascript", source, super::LENGTH);
        let length = diagnostics.iter().find(|d| d.start.line == 193).unwrap();
        assert!(length.message.contains("only if you need a boolean"));
    }

    #[test]
    fn qualifies_top_level_await_advice_for_commonjs_targets() {
        let source =
            include_str!("../../../../../test/fixtures/oss/etherpad-migrateDirtyDBtoRealDB.ts");
        let diagnostics = findings("typescript", source, super::TOP_LEVEL);
        let iife = diagnostics.iter().find(|d| d.start.line == 13).unwrap();
        assert!(iife.message.contains("If your module target supports"));
    }

    #[test]
    fn checks_whether_undefined_arguments_can_be_omitted() {
        let source =
            include_str!("../../../../../test/fixtures/oss/typescript-moduleNameResolver.ts");
        let diagnostics = findings("typescript", source, super::UNDEFINED);
        for line in [2634, 2645] {
            let call = diagnostics.iter().find(|d| d.start.line == line).unwrap();
            assert!(call.message.contains("only if the argument is optional"));
        }
    }

    fn findings(language: &str, source: &str, rule: &str) -> Vec<lint::Diagnostic> {
        let options = serde_json::from_value(json!({"rules": {(rule):"error"}})).unwrap();
        let tree = parse::parse(language, source).unwrap().1;
        let diagnostics = lint::lint(language, source, source, &[], tree, &options);
        assert!(!diagnostics.iter().any(|d| d.rule == "syntax-error"));
        diagnostics.into_iter().filter(|d| d.rule == rule).collect()
    }

    #[test]
    fn recognizes_library_helpers_with_builtin_method_names() {
        let factory = include_str!("../../../../../test/fixtures/oss/docgen-Error.ts");
        let curried =
            include_str!("../../../../../test/fixtures/oss/t3code-ProviderCommitBatch.ts");
        let children = include_str!("../../../../../test/fixtures/oss/react-grid-layout-utils.ts");
        for (source, rule) in [
            (factory, super::THROW),
            (curried, super::THROW),
            (children, super::FOR_EACH),
        ] {
            let rules = json!({(rule):"error"});
            let options = serde_json::from_value(json!({"rules": rules})).unwrap();
            let tree = parse::parse("typescript", source).unwrap().1;
            let diagnostics = lint::lint("typescript", source, source, &[], tree, &options);
            assert!(
                !diagnostics
                    .iter()
                    .any(|d| d.rule == rule || d.rule == "syntax-error")
            );
        }
        assert_eq!(
            fix(factory, &json!({(super::THROW):"error"}), true),
            factory
        );
    }

    #[test]
    fn safe_edits_keep_coercion_and_constructor_behavior() {
        let rules = json!({"eqeqeq":"error", "object-shorthand":"warning"});
        let source = r#"export const test = (value) => ({
  value: value,
  'name': name,
  label: /* keep */ label,
  __proto__: __proto__,
  make: function() {},
  check: typeof value == 'number' && value != null && 1 == 1n,
});"#;
        let safe = r#"export const test = (value) => ({
  value,
  name,
  label: /* keep */ label,
  __proto__: __proto__,
  make: function() {},
  check: typeof value === 'number' && value != null && 1 == 1n,
});"#;
        assert_eq!(fix(source, &rules, false), safe);
        let changed = fix(source, &rules, true);
        assert!(changed.contains("make() {}"));
        assert!(changed.contains("value !== null && 1 === 1n"));
        assert_eq!(fix(&changed, &rules, true), changed);
    }

    #[test]
    fn edits_only_requested_rules_and_preserves_comments_and_directives() {
        let rules = json!({
            "typescript/consistent-type-definitions":"warning",
            "unicorn/prefer-number-properties":"error",
            "unicorn/prefer-node-protocol":"error",
            "unicorn/require-array-join-separator":"error",
            "unicorn/no-unnecessary-array-flat-depth":"error",
            "unicorn/no-unnecessary-slice-end":"off"
        });
        let source = r#"export type Data<T> = ({ items: T[] });
export type Copy<T> = { [K in keyof T]: T[K] };
export type Path = import('path').ParsedPath;
// oxlint-disable-next-line unicorn/prefer-node-protocol
export { readFile } from 'fs';
export function run(items, parseInt) {
  return [parseInt(items), parseFloat('1'), items.slice(0, items.length), items.flat(/* depth */ 1).join()];
}"#;
        let expected = r#"export interface Data<T> { items: T[] }
export type Copy<T> = { [K in keyof T]: T[K] };
export type Path = import('node:path').ParsedPath;
// oxlint-disable-next-line unicorn/prefer-node-protocol
export { readFile } from 'fs';
export function run(items, parseInt) {
  return [parseInt(items), Number.parseFloat('1'), items.slice(0, items.length), items.flat(/* depth */ 1).join(',')];
}"#;
        assert_eq!(fix(source, &rules, false), source);
        assert_eq!(fix(source, &rules, true), expected);
    }

    #[test]
    fn renames_and_rewrites_without_changing_behavior() {
        let rules = json!({
            "unicorn/catch-error-name":"error",
            "unicorn/no-useless-undefined":"error",
            "unicorn/prefer-optional-catch-binding":"error",
            "unicorn/prefer-string-raw":"error",
            "unicorn/switch-case-braces":"error"
        });
        let source = r#"'a\\b';
try { run(); } catch (e) { run({ e }, () => e); }
try { run(); } catch (e) { const error = e; run(error); }
try { run(); } catch (e) { run(e, error); }
try { run(); } catch (e) { var e = 1; }
run().catch(function (e) { var e = 1; run(e); });
try { run(); } catch /* why */ (unused) {}
const names = { 'a\\b': 'a\\b' };
switch (names) { case 1: let shared = undefined; break; default: shared = 1; }
switch (names) { case 1: run(); }"#;
        let expected = r#"'a\\b';
try { run(); } catch (error) { run({ e: error }, () => error); }
try { run(); } catch (e) { const error = e; run(error); }
try { run(); } catch (e) { run(e, error); }
try { run(); } catch (e) { var e = 1; }
run().catch(function (e) { var e = 1; run(e); });
try { run(); } catch /* why */ (error) {}
const names = { 'a\\b': String.raw`a\b` };
switch (names) { case 1: let shared; break; default: { shared = 1; } }
switch (names) { case 1: { run(); } }"#;
        assert_eq!(fix(source, &rules, false), expected);
    }

    #[test]
    fn preserves_inferred_undefined_return_types_in_safe_fixes() {
        let rules = json!({(super::UNDEFINED): "error"});
        let registry = include_str!("../../../../../test/fixtures/oss/playwright-registry.ts");
        let batch = include_str!("../../../../../test/fixtures/oss/t3code-ProviderCommitBatch.ts");
        for (source, line) in [(registry, 796), (registry, 814), (batch, 150)] {
            let fixed = fix(source, &rules, false);
            assert_eq!(fixed.lines().nth(line - 1), source.lines().nth(line - 1));
        }
    }

    #[test]
    fn separates_types_from_values_in_an_import() {
        let rules = json!({"typescript/consistent-type-imports":"error"});
        let source = "import Base, { First, second } from 'a';
import { Both } from 'b';
import { Kept, /* why */ used } from 'c';
export const made: [First, Both, Kept] = second(Base, used);";
        let expected = "import type { First } from 'a';
import Base, { second } from 'a';
import type { Both } from 'b';
import { Kept, /* why */ used } from 'c';
export const made: [First, Both, Kept] = second(Base, used);";
        for (unsafe_edits, fixed) in [(false, source), (true, expected)] {
            assert_eq!(fix(source, &rules, unsafe_edits), fixed);
        }
    }

    fn fix(source: &str, rules: &serde_json::Value, unsafe_edits: bool) -> String {
        let options: lint::Options = serde_json::from_value(json!({
            "rules": rules,
            "unsafe": unsafe_edits,
        }))
        .unwrap();
        options.validate().unwrap();
        lint::fix(source, "typescript", &options, |text| {
            parse::parse("typescript", text).unwrap().1
        })
    }
}
