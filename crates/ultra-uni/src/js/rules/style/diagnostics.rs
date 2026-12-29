use crate::{lint, parse};
use serde_json::json;

#[test]
fn leaves_query_sort_specifications_alone() {
    let source = include_str!("../../../../../../test/fixtures/oss/librechat-message.ts");
    assert_no_findings(
        "typescript",
        source,
        super::SORT,
        &[2989, 3006, 5161, 5162, 5166, 5309, 5336, 5740],
    );
}

#[test]
fn keeps_functions_that_capture_local_jsx_components_in_scope() {
    let source = include_str!("../../../../../../test/fixtures/oss/scira-page.tsx");
    assert_no_findings("tsx", source, super::SCOPING, &[1281, 1331]);
}

#[test]
fn preserves_imports_used_by_ambient_aliases() {
    let source = include_str!("../../../../../../test/fixtures/oss/preact-compat-index.d.ts");
    assert_no_findings("typescript", source, super::TYPE_IMPORTS, &[2]);
}

#[test]
fn requires_a_return_type_on_ambient_functions() {
    let source = include_str!("../../../../../../test/fixtures/oss/vue-global.d.ts");
    let diagnostics = findings("typescript", source, super::RETURN_TYPE);
    assert!(diagnostics.iter().any(|d| d.start.line == 22));
}

#[test]
fn requires_return_types_on_overloads_and_abstract_methods() {
    let source = include_str!("../../../../../../test/fixtures/oss/nest-http-adapter.ts");
    let diagnostics = findings("typescript", source, super::RETURN_TYPE);
    for line in [122, 123, 542] {
        assert!(diagnostics.iter().any(|d| d.start.line == line));
    }
}

#[test]
fn leaves_asserted_assignment_targets_indexed() {
    let source = include_str!("../../../../../../test/fixtures/oss/mermaid-layered.ts");
    assert_no_findings("typescript", source, super::AT, &[1671, 1672]);
}

#[test]
fn avoids_array_edits_on_typed_arrays_and_array_like_objects() {
    let typed = include_str!("../../../../../../test/fixtures/oss/babylon-liteTranscoder.ts");
    let nodes = include_str!("../../../../../../test/fixtures/oss/angularjs-Angular.js");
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
    let append = include_str!("../../../../../../test/fixtures/oss/jquery-selector-append.js");
    let query = include_str!("../../../../../../test/fixtures/oss/jquery-selector.js");
    let units = include_str!("../../../../../../test/fixtures/oss/zod-util.ts");
    let json = include_str!("../../../../../../test/fixtures/oss/zod-from-json-schema.ts");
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
    let source = include_str!("../../../../../../test/fixtures/oss/angularjs-Angular.js");
    let diagnostics = findings("javascript", source, super::LENGTH);
    let length = diagnostics.iter().find(|d| d.start.line == 193).unwrap();
    assert!(length.message.contains("only if you need a boolean"));
}

#[test]
fn qualifies_top_level_await_advice_for_commonjs_targets() {
    let source =
        include_str!("../../../../../../test/fixtures/oss/etherpad-migrateDirtyDBtoRealDB.ts");
    let diagnostics = findings("typescript", source, super::TOP_LEVEL);
    let iife = diagnostics.iter().find(|d| d.start.line == 13).unwrap();
    assert!(iife.message.contains("If your module target supports"));
}

#[test]
fn checks_whether_undefined_arguments_can_be_omitted() {
    let source =
        include_str!("../../../../../../test/fixtures/oss/typescript-moduleNameResolver.ts");
    let diagnostics = findings("typescript", source, super::UNDEFINED);
    for line in [2634, 2645] {
        let call = diagnostics.iter().find(|d| d.start.line == line).unwrap();
        assert!(call.message.contains("only if the argument is optional"));
    }
}

fn assert_no_findings(language: &str, source: &str, rule: &str, lines: &[u32]) {
    let diagnostics = findings(language, source, rule);
    assert!(!diagnostics.iter().any(|d| lines.contains(&d.start.line)));
}

fn findings(language: &str, source: &str, rule: &str) -> Vec<lint::Diagnostic> {
    let options = serde_json::from_value(json!({"rules": {(rule):"error"}})).unwrap();
    let tree = parse::parse(language, source).unwrap().1;
    let diagnostics = lint::lint(language, source, source, &[], tree, &options);
    assert!(!diagnostics.iter().any(|d| d.rule == "syntax-error"));
    diagnostics.into_iter().filter(|d| d.rule == rule).collect()
}
