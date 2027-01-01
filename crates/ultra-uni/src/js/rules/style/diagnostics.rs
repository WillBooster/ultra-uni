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
fn preserves_runtime_imports_for_decorator_metadata() {
    let source = include_str!("../../../../../../test/fixtures/oss/ti-broish-me.controller.ts");
    assert_no_findings("typescript", source, super::TYPE_IMPORTS, &[13, 14, 15, 18]);
}

#[test]
fn reports_imports_erased_from_decorator_metadata() {
    let source = include_str!("../../../../../../test/fixtures/oss/ti-broish-user.dto.ts");
    let diagnostics = findings("typescript", source, super::TYPE_IMPORTS);
    assert!(diagnostics.iter().any(|d| d.start.line == 22));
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
fn reports_operations_without_prescribing_runtime_changes() {
    let nodes = include_str!("../../../../../../test/fixtures/oss/angularjs-Angular.js");
    let units = include_str!("../../../../../../test/fixtures/oss/zod-util.ts");
    let json = include_str!("../../../../../../test/fixtures/oss/zod-from-json-schema.ts");
    let migration =
        include_str!("../../../../../../test/fixtures/oss/etherpad-migrateDirtyDBtoRealDB.ts");
    for (language, source, rule, line, operation) in [
        ("javascript", nodes, super::LENGTH, 193, "check omits"),
        (
            "typescript",
            units,
            super::CODE_POINT,
            1010,
            "UTF-16 code unit",
        ),
        ("typescript", json, super::CLONE, 926, "JSON serialization"),
        (
            "typescript",
            migration,
            super::TOP_LEVEL,
            13,
            "runs immediately",
        ),
    ] {
        let diagnostics = findings(language, source, rule);
        let mut matched = diagnostics
            .iter()
            .filter(|d| d.start.line == line)
            .peekable();
        assert!(matched.peek().is_some(), "{rule} on line {line}");
        for call in matched {
            assert!(call.message.contains(operation), "{}", call.message);
            assert!(call.fix.is_none());
        }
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
