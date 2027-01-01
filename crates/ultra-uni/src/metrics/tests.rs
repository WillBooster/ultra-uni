use super::Detail;

#[test]
fn cpp_attributes_after_the_name_preserve_the_declarator() {
    let source = include_str!("../../../../test/fixtures/oss/gd-table_table.h");
    assert_eq!(function_at("cpp", source, 346)["name"], "set_state");
}

#[test]
fn implicit_lambda_parameters_count_even_with_modifiers() {
    let source = include_str!("../../../../test/fixtures/oss/netcord-TryParseDelegate.cs");
    assert_eq!(function_at("csharp", source, 11)["parameterCount"], 2);
}

#[test]
fn symbol_keyed_methods_keep_their_written_names() {
    let source = include_str!("../../../../test/fixtures/oss/rxjs-observable-polyfill.ts");
    assert_eq!(
        function_at("typescript", source, 147)["name"],
        "[closeSubscriber]"
    );
    let source = include_str!("../../../../test/fixtures/oss/cordis-utils.ts");
    assert_eq!(
        function_at("typescript", source, 33)["name"],
        "[Symbol.iterator]"
    );
}

#[test]
fn rejecting_ruby_keyword_arguments_adds_no_input() {
    let source = include_str!("../../../../test/fixtures/oss/ruby-subclass_compatible.rb");
    assert_eq!(function_at("ruby", source, 228)["parameterCount"], 1);
}

#[test]
fn a_php_set_hook_takes_the_assigned_value() {
    let source = include_str!("../../../../test/fixtures/oss/symfony-starter-User.php");
    let setter = function_at("php", source, 47);
    assert_eq!(setter["name"], "set");
    assert_eq!(setter["parameterCount"], 1);
}

#[test]
fn indexer_accessors_take_the_indices_and_the_assigned_value_on_write() {
    let source = include_str!("../../../../test/fixtures/oss/newtonsoft-json-JArray.cs");
    assert_eq!(function_at("csharp", source, 290)["parameterCount"], 1);
    assert_eq!(function_at("csharp", source, 291)["parameterCount"], 2);
}

#[test]
fn a_java_compact_constructor_takes_the_record_components() {
    let source = include_str!("../../../../test/fixtures/oss/kafka-LeaderAndEpoch.java");
    assert_eq!(function_at("java", source, 25)["parameterCount"], 2);
}

#[test]
fn haskell_invisible_type_binders_do_not_occupy_value_slots() {
    let source = include_str!("../../../../test/fixtures/oss/sheaf-lang-Lambda.hs");
    assert_eq!(function_at("haskell", source, 190)["parameterCount"], 2);
}

#[test]
fn dart_type_parameters_do_not_replace_the_input_list() {
    let source = include_str!("../../../../test/fixtures/oss/dart-collection-algorithms.dart");
    assert_eq!(function_at("dart", source, 78)["parameterCount"], 3);
    assert_eq!(function_at("dart", source, 150)["parameterCount"], 3);
}

#[test]
fn a_dart_local_function_has_its_own_signature() {
    let source = include_str!("../../../../test/fixtures/oss/dart-async-stream_zip.dart");
    let local = function_at("dart", source, 34);
    assert_eq!(local["name"], "handleData");
    assert_eq!(local["parameterCount"], 2);
}

#[test]
fn haskell_infix_operands_and_trailing_patterns_all_count() {
    let source = include_str!("../../../../test/fixtures/oss/constrained-monads-Constrained.hs");
    assert_eq!(function_at("haskell", source, 510)["parameterCount"], 3);
}

#[test]
fn cpp_explicit_object_parameters_are_receivers() {
    let source = include_str!("../../../../test/fixtures/oss/oxylus-Option.hpp");
    assert_eq!(function_at("cpp", source, 102)["parameterCount"], 0);
    assert_eq!(function_at("cpp", source, 116)["parameterCount"], 1);
}

#[test]
fn names_operator_declarations_by_their_operator_or_conversion_target() {
    let point = include_str!("../../../../test/fixtures/oss/dotnet-Point.cs");
    assert_eq!(
        function_at("csharp", point, 79)["name"],
        "implicit operator PointF"
    );
    assert_eq!(
        function_at("csharp", point, 84)["name"],
        "explicit operator Size"
    );
    assert_eq!(function_at("csharp", point, 89)["name"], "operator +");
    let value = include_str!("../../../../test/fixtures/oss/dart-async-value.dart");
    assert_eq!(function_at("dart", value, 40)["name"], "operator ==");
}

#[test]
fn extension_receivers_are_not_argument_slots() {
    let source = include_str!("../../../../test/fixtures/oss/newtonsoft-json-StringUtils.cs");
    assert_eq!(function_at("csharp", source, 324)["parameterCount"], 1);
}

#[test]
fn named_dart_constructors_include_the_constructor_identifier() {
    let source = include_str!("../../../../test/fixtures/oss/http-multipart_file.dart");
    assert_eq!(
        function_at("dart", source, 60)["name"],
        "MultipartFile.fromBytes"
    );
    assert_eq!(
        function_at("dart", source, 73)["name"],
        "MultipartFile.fromString"
    );
}

#[test]
fn cpp_conversion_names_include_the_target_reference_and_exclude_method_qualifiers() {
    let source = include_str!("../../../../test/fixtures/oss/fmt-base.h");
    assert_eq!(
        function_at("cpp", source, 2980)["name"],
        "operator OutputIt&"
    );
}

#[test]
fn cpp_method_names_exclude_all_enclosing_scopes() {
    let source = include_str!("../../../../test/fixtures/oss/nlohmann-json-doctest.h");
    assert_eq!(function_at("cpp", source, 5299)["name"], "writeText");
}

#[test]
fn a_discarded_rust_closure_argument_occupies_a_slot() {
    let source = include_str!("../../../../test/fixtures/oss/arrayvec-array_string.rs");
    assert_eq!(function_at("rust", source, 519)["parameterCount"], 1);
}

#[test]
fn haskell_lambda_case_takes_one_input() {
    let source = include_str!("../../../../test/fixtures/oss/hls-Hlint.hs");
    assert_eq!(function_at("haskell", source, 137)["parameterCount"], 1);
}

fn function_at(language: &str, source: &str, line: u32) -> serde_json::Value {
    detailed(language, source)["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|function| function["start"]["line"] == line)
        .unwrap()
        .clone()
}

#[test]
fn counts_explicit_input_slots_in_declarations() {
    for (language, source) in [
        ("c", "int (*f(int x, int y))(int) { return 0; }"),
        ("cpp", "int T::f(int a, int b) { return a+b; }"),
        ("csharp", "class T { int f(int a, params int[] b) => a; }"),
        ("dart", "class T { int f(int x, {int y = 2}) => x; }"),
        ("dunlin", "fn f(a: Nat, b: Nat) -> Nat { a + b }"),
        ("go", "package p\nfunc (p T) f(a, b int) {}\n"),
        ("haskell", "f x y = x + y\n"),
        ("java", "class T { void f(T this, int a, int... b) {} }"),
        ("javascript", "function f({a, b}, ...xs) {}"),
        ("kotlin", "fun f(x: Int = 1, y: Int) = x + y"),
        ("php", "<?php function f($x, ...$rest) {}"),
        ("python", "def f(a, /, *, b=1): pass\n"),
        ("ruby", "def f(x, &blk)\nend\n"),
        ("rust", "fn f(&self, #[cfg(test)] a: u8, b: u8) {}"),
        (
            "typescript",
            "function f(this: T, a: number, b?: string) {}",
        ),
        ("zig", "fn f(a: i32, b: i32) i32 { return a+b; }"),
    ] {
        let result = detailed(language, source);
        let function = &result["functions"][0];
        assert_eq!(function["name"], "f", "{language}: {result}");
        assert_eq!(function["parameterCount"], 2, "{language}: {result}");
    }
}

#[test]
fn reports_the_largest_observed_signature_for_a_shared_body() {
    let source = "#if X\nint f(void)\n#else\nint g(int a, int b)\n#endif\n{ return 0; }\n";
    let result = detailed("c", source);
    assert_eq!(result["functionCount"], 1);
    assert_eq!(result["functions"][0]["name"], "f");
    assert_eq!(result["functions"][0]["parameterCount"], 2);
}

#[test]
fn code_line_numbers_follow_each_line_classifier() {
    for (language, source) in [
        ("text", "α\n\nβ\n"),
        ("jsonc", "{\r\n// comment\r\n}"),
        ("typescript", "let x = 1; /*\n * comment\n */ x++;"),
    ] {
        let result = detailed(language, source);
        assert_eq!(result["codeLineNumbers"], serde_json::json!([1, 3]));
        assert_eq!(result["bytes"], source.len());
    }
}

fn detailed(language: &str, source: &str) -> serde_json::Value {
    let measured = crate::measure_source(language, source, Detail::Detailed).unwrap();
    serde_json::to_value(measured).unwrap()
}

#[test]
fn ranks_three_disjoint_blocks_beneath_a_wrapper_at_their_enclosing_depth() {
    let source = "function run(items) {
  for (const item of items) {
    if (a) b();
    if (c) d();
    if (e) f();
    if (g && h) i('🌊');
  }
}";
    let function = function_at("javascript", source, 1);
    assert_eq!(function["cognitiveComplexity"], 10);
    assert_eq!(
        function["cognitiveBlocks"],
        serde_json::json!([
            {"start": {"line": 6, "column": 5}, "end": {"line": 6, "column": 25}, "cognitiveComplexity": 3},
            {"start": {"line": 3, "column": 5}, "end": {"line": 3, "column": 16}, "cognitiveComplexity": 2},
            {"start": {"line": 4, "column": 5}, "end": {"line": 4, "column": 16}, "cognitiveComplexity": 2}
        ])
    );
}

#[test]
fn ranks_a_nested_function_as_one_named_block() {
    let source = "function run() {
  function find() {
    if (x) return 1;
    if (y) return 2;
  }
  return find();
}";
    let result = detailed("javascript", source);
    assert_eq!(
        result["functions"][0]["cognitiveBlocks"],
        serde_json::json!([{
            "start": {"line": 2, "column": 3}, "end": {"line": 5, "column": 4},
            "name": "find", "cognitiveComplexity": 4
        }])
    );
    let blocks = result["functions"][1]["cognitiveBlocks"]
        .as_array()
        .unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0]["cognitiveComplexity"], 1);
}

#[test]
fn charges_the_nested_function_at_its_enclosing_depth() {
    let source = "function f(x) {\n  if (x) {\n    return y => y && x && z ? 1 : 0;\n  }\n}";
    let result = detailed("javascript", source);
    let functions = &result["functions"];
    assert_eq!(functions[0]["cognitiveComplexity"], 5);
    assert_eq!(
        functions[0]["cognitiveContributions"],
        serde_json::json!([
            {"start": {"line": 2, "column": 3}, "kind": "syntax", "points": 1},
            {"start": {"line": 3, "column": 12}, "kind": "nested-function", "points": 4}
        ])
    );
    assert_eq!(functions[1]["cognitiveComplexity"], 2);
    assert_eq!(
        functions[1]["cognitiveContributions"],
        serde_json::json!([
            {"start": {"line": 3, "column": 17}, "kind": "syntax", "points": 1},
            {"start": {"line": 3, "column": 19}, "kind": "logical", "points": 1}
        ])
    );
}

#[test]
fn attributes_directive_conditions_and_shared_statements_once() {
    let source = "int f(int x) {\n#if A && B\n if (x) return 1;\n#else\n x++;\n#endif\n return x ? 2 : 3;\n}";
    let result = detailed("c", source);
    let function = &result["functions"][0];
    assert_eq!(function["cognitiveComplexity"], 6);
    assert_eq!(function["cognitiveBlocks"], serde_json::json!([]));
    assert_eq!(
        function["cognitiveContributions"],
        serde_json::json!([
            {"start": {"line": 2, "column": 1}, "kind": "directive", "points": 2},
            {"start": {"line": 3, "column": 2}, "kind": "syntax", "points": 2},
            {"start": {"line": 4, "column": 1}, "kind": "directive", "points": 1},
            {"start": {"line": 7, "column": 9}, "kind": "syntax", "points": 1}
        ])
    );
}

#[test]
fn summaries_count_nested_functions_and_group_equations_without_retaining_bodies() {
    for (language, source) in [
        ("javascript", "const f = x => y => x && y;"),
        ("haskell", "f 0 = 1\nf n = n * f (n - 1)\ng x = f x\n"),
    ] {
        let full = detailed(language, source);
        let (spec, tree) = crate::parse::parse(language, source).unwrap();
        let scan = super::scan(
            source,
            tree.unwrap().root_node(),
            spec.profile.unwrap(),
            &|_| 0,
            &[],
            super::ScanMode::Single(Detail::Summary),
        );
        assert!(scan.functions.is_empty(), "{language}");
        let summary = super::Merged::single(scan, source, Detail::Summary);
        let summary = serde_json::to_value(summary).unwrap();
        assert_eq!(summary["functionCount"], 2);
        for (key, value) in summary.as_object().unwrap() {
            assert_eq!(value, &full[key], "{language}: {key}");
        }
    }
}
