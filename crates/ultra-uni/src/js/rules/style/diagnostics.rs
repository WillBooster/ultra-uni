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
fn keeps_top_level_block_declarations_in_non_strict_javascript() {
    let form = include_str!("../../../../../../test/fixtures/oss/formdata-FormData.js");
    let cli = include_str!("../../../../../../test/fixtures/oss/pino-pretty-bin.js");
    assert_no_findings("javascript", form, super::SCOPING, &[72, 83, 101, 110]);
    assert_no_findings("javascript", cli, super::SCOPING, &[103]);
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
fn leaves_asserted_assignment_targets_indexed() {
    let source = include_str!("../../../../../../test/fixtures/oss/mermaid-layered.ts");
    assert_no_findings("typescript", source, super::AT, &[1671, 1672]);
}

#[test]
fn reports_operations_without_prescribing_runtime_changes() {
    let typed = include_str!("../../../../../../test/fixtures/oss/babylon-liteTranscoder.ts");
    let stage = include_str!("../../../../../../test/fixtures/oss/konva-Stage.ts");
    let nodes = include_str!("../../../../../../test/fixtures/oss/angularjs-Angular.js");
    let append = include_str!("../../../../../../test/fixtures/oss/jquery-selector-append.js");
    let query = include_str!("../../../../../../test/fixtures/oss/jquery-selector.js");
    let units = include_str!("../../../../../../test/fixtures/oss/zod-util.ts");
    let json = include_str!("../../../../../../test/fixtures/oss/zod-from-json-schema.ts");
    let migration =
        include_str!("../../../../../../test/fixtures/oss/etherpad-migrateDirtyDBtoRealDB.ts");
    for (language, source, rule, line, operation) in [
        ("typescript", stage, super::NULL, 330, "API and its callers"),
        ("typescript", typed, super::NULL, 13, "API and its callers"),
        (
            "typescript",
            typed,
            super::SPREAD,
            75,
            "slices the full range",
        ),
        ("javascript", nodes, super::AT, 2039, "counts back"),
        ("javascript", nodes, super::LENGTH, 193, "check omits"),
        ("javascript", append, super::APPEND, 548, "appends a child"),
        ("javascript", append, super::APPEND, 705, "appends a child"),
        (
            "javascript",
            query,
            super::QUERY,
            416,
            "getElementsByClassName",
        ),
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

#[test]
fn preserves_errors_from_feature_checks() {
    let valtio = include_str!("../../../../../../test/fixtures/oss/valtio-vanilla.ts");
    assert_no_findings("typescript", valtio, super::TYPE_ERROR, &[940]);
    let librechat = include_str!("../../../../../../test/fixtures/oss/librechat-message.ts");
    let diagnostics = findings("typescript", librechat, super::TYPE_ERROR);
    let plugin = diagnostics.iter().find(|d| d.start.line == 5810).unwrap();
    assert!(plugin.message.contains("throws a generic `Error`"));
    assert!(plugin.fix.is_none());
}

#[test]
fn avoids_suggesting_a_shadowing_catch_name() {
    let source = include_str!("../../../../../../test/fixtures/oss/hono-jsx-components.ts");
    let diagnostics = findings("typescript", source, super::CATCH_NAME);
    let catch = diagnostics.iter().find(|d| d.start.line == 165).unwrap();
    assert!(catch.message.contains("shadow"));
}

#[test]
fn keeps_quoted_jsx_attributes_verbatim() {
    let source =
        include_str!("../../../../../../test/fixtures/oss/weworker-UserFilesSidePanel.jsx");
    assert_no_findings("javascript", source, super::ESCAPES, &[386]);
}

#[test]
fn keeps_new_syntax_out_of_safe_fixes() {
    let angular = include_str!("../../../../../../test/fixtures/oss/angularjs-Angular.js");
    let jquery = include_str!("../../../../../../test/fixtures/oss/jquery-selector-append.js");
    for (source, rule, lines) in [
        (angular, super::RAW, &[731, 733][..]),
        (angular, super::OPTIONAL_CATCH, &[1155, 1379]),
        (angular, super::SEPARATORS, &[1348]),
        (jquery, super::SEPARATORS, &[134]),
    ] {
        let diagnostics = findings("javascript", source, rule);
        for &line in lines {
            let diagnostic = diagnostics.iter().find(|d| d.start.line == line).unwrap();
            assert!(diagnostic.fix == Some(lint::Safety::Unsafe));
        }
    }
}

#[test]
fn preserves_parenthesized_reduce_accumulators() {
    let source = include_str!("../../../../../../test/fixtures/oss/webpack-config-cli.js");
    assert_no_findings("javascript", source, super::UNDEFINED, &[487, 514]);
}

#[test]
fn reports_index_guards_without_removing_them() {
    let vscode = include_str!("../../../../../../test/fixtures/oss/vscode-markdownRenderer.ts");
    let corejs = include_str!("../../../../../../test/fixtures/oss/corejs-array-includes.js");
    for (language, source, line) in [("typescript", vscode, 1301), ("javascript", corejs, 41)] {
        let diagnostics = findings(language, source, super::UNDEFINED);
        let guard = diagnostics.iter().find(|d| d.start.line == line).unwrap();
        assert!(guard.fix.is_none());
    }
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
