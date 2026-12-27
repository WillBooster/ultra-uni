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
fn halstead_counts_ruby_calls_without_parentheses() {
    let iterators = include_str!("../../../../test/fixtures/oss/puppet-tree_iterators.rb");
    for (line, count) in [(184, 6), (241, 8)] {
        assert_eq!(
            function_at("ruby", iterators, line)["halstead"]["totalOperators"],
            count
        );
    }
    let source = include_str!("../../../../test/fixtures/oss/fileutils-fileutils.rb");
    let result = detailed("ruby", source);
    let functions = result["functions"].as_array().unwrap();
    for name in ["ln_sf", "rm_f"] {
        let wrapper = functions.iter().find(|f| f["name"] == name).unwrap();
        assert_eq!(wrapper["halstead"]["totalOperators"], 1);
    }
}

#[test]
fn halstead_counts_distinct_spellings_and_occurrences() {
    let result = detailed("javascript", "function f(x) { return x + x; }");
    let metrics = &result["halstead"];
    assert_eq!(metrics, &result["functions"][0]["halstead"]);
    assert_eq!(
        metrics,
        &serde_json::json!({
            "distinctOperators": 2, "totalOperators": 2,
            "distinctOperands": 2, "totalOperands": 4,
            "vocabulary": 4, "length": 6, "volume": 12.0, "difficulty": 2.0, "effort": 24.0
        })
    );
}

#[test]
fn halstead_counts_the_same_typed_addition_across_grammars() {
    for (language, source) in [
        ("c", "int f(int x) { return x + x; }"),
        ("cpp", "int f(int x) { return x + x; }"),
        ("csharp", "class X { int F(int x) { return x + x; } }"),
        ("dart", "int f(int x) { return x + x; }"),
        ("go", "package p\nfunc f(x int) int { return x + x }"),
        ("java", "class X { int f(int x) { return x + x; } }"),
        ("kotlin", "fun f(x: Int): Int { return x + x }"),
        ("python", "def f(x: int) -> int:\n    return x + x\n"),
        ("rust", "fn f(x: i32) -> i32 { return x + x; }"),
        (
            "typescript",
            "function f(x: number): number { return x + x; }",
        ),
        ("zig", "fn f(x: i32) i32 { return x + x; }"),
    ] {
        let result = detailed(language, source);
        let metrics = &result["functions"][0]["halstead"];
        assert_eq!(metrics["totalOperators"], 2, "{language}: {metrics}");
        assert_eq!(metrics["distinctOperands"], 3, "{language}: {metrics}");
        assert_eq!(metrics["totalOperands"], 6, "{language}: {metrics}");
    }
}

#[test]
fn summaries_count_nested_functions_and_group_equations_without_retaining_bodies() {
    for (language, source) in [
        ("javascript", "const f = x => y => x && y;"),
        ("haskell", "f 0 = 1\nf n = n * f (n - 1)\ng x = f x\n"),
    ] {
        let full = detailed(language, source);
        let summary = crate::measure_source(language, source, Detail::Summary).unwrap();
        let summary = serde_json::to_value(summary).unwrap();
        assert_eq!(summary["functionCount"], 2);
        for (key, value) in summary.as_object().unwrap() {
            assert_eq!(value, &full[key], "{language}: {key}");
        }
    }
}

#[test]
fn halstead_includes_a_nested_function_in_its_parent_once() {
    let source = "const x = 1; function f(x) { return y => x + y; }";
    let result = detailed("javascript", source);
    let functions = &result["functions"];
    assert_eq!(result["halstead"]["length"], 11);
    assert_eq!(functions[0]["halstead"]["length"], 8);
    assert_eq!(functions[0]["halstead"]["distinctOperands"], 3);
    assert_eq!(functions[1]["halstead"]["length"], 5);
    assert_eq!(functions[1]["halstead"]["distinctOperands"], 2);
}

#[test]
fn halstead_unites_shared_headers_and_live_arms() {
    let source = "#if X\nint f(int a)\n#else\nint g(int a)\n#endif\n{\n#if Y\na++;\n#else\na--;\n#endif\n#if 0\na += 1;\n#endif\nreturn a;\n}";
    let result = detailed("c", source);
    assert_eq!(result["halstead"], result["functions"][0]["halstead"]);
    assert_eq!(result["halstead"]["totalOperators"], 3);
    assert_eq!(result["halstead"]["totalOperands"], 11);
    assert_eq!(result["halstead"]["distinctOperands"], 4);
}

#[test]
fn halstead_keeps_literals_whole_and_measures_interpolations() {
    let source = r#"function f(x?: string) { return ["", "a\nb", `hello ${x ?? ""}`]; }"#;
    let result = detailed("typescript", source);
    let metrics = &result["halstead"];
    assert_eq!(metrics["totalOperators"], 2);
    assert_eq!(metrics["distinctOperands"], 6);
    assert_eq!(metrics["totalOperands"], 8);
}

#[test]
fn halstead_distinguishes_call_and_access_from_grouping_and_literals() {
    let result = detailed("typescript", "function f(x) { return [g((x[0])), g(x)]; }");
    let metrics = &result["halstead"];
    assert_eq!(metrics["totalOperators"], 4);
    assert_eq!(metrics["distinctOperators"], 3);
}

#[test]
fn halstead_has_finite_zeroes_for_an_empty_vocabulary_or_no_operands() {
    for source in ["// comment", "return;"] {
        let result = detailed("javascript", source);
        let metrics = &result["halstead"];
        assert_eq!(metrics["volume"], 0.0);
        assert_eq!(metrics["difficulty"], 0.0);
        assert_eq!(metrics["effort"], 0.0);
    }
    assert!(detailed("json", "{}").get("halstead").is_none());
}

#[test]
fn halstead_excludes_generic_and_parameter_delimiters() {
    let ascii = include_str!("../../../../test/fixtures/oss/zig-ascii.zig");
    let lower = function_at("zig", ascii, 273);
    assert_eq!(lower["halstead"]["totalOperators"], 15);
    let array = include_str!("../../../../test/fixtures/oss/newtonsoft-json-JArray.cs");
    let string = include_str!("../../../../test/fixtures/oss/arrayvec-array_string.rs");
    let enumerable = include_str!("../../../../test/fixtures/oss/rails-enumerable.rb");
    let loader = include_str!("../../../../test/fixtures/oss/rquickjs-module_loader.rs");
    for (language, source, line, count) in [
        ("csharp", array, 53, 1),
        ("rust", string, 519, 1),
        ("rust", string, 640, 12),
        ("rust", loader, 50, 2),
        ("ruby", enumerable, 150, 1),
    ] {
        let f = function_at(language, source, line);
        assert_eq!(f["halstead"]["totalOperators"], count, "{language}:{line}");
    }
    let lines = crate::lint::LineIndex::new(loader);
    assert!(!halstead_tokens("rust", loader).iter().any(|t| {
        matches!(lines.position(t.range.start).line, 11 | 40)
            && matches!(&loader[t.range.clone()], "<" | ">" | "for")
    }));
}

#[test]
fn halstead_counts_kotlin_calls_with_only_a_trailing_lambda() {
    let source = include_str!("../../../../test/fixtures/oss/okio-Okio.kt");
    assert_eq!(
        function_at("kotlin", source, 54)["halstead"]["totalOperators"],
        27
    );
}

#[test]
fn halstead_counts_haskell_expression_applications() {
    let source = include_str!("../../../../test/fixtures/oss/constrained-monads-Constrained.hs");
    for line in [545, 588] {
        let f = function_at("haskell", source, line);
        assert_eq!(f["halstead"]["totalOperators"], 2);
    }
    let utils = include_str!("../../../../test/fixtures/oss/hls-Class-Utils.hs");
    let f = function_at("haskell", utils, 32);
    assert_eq!(f["halstead"]["totalOperators"], 13);
}

#[test]
fn halstead_counts_literal_operands_across_grammars() {
    let script = include_str!("../../../../test/fixtures/oss/laravel-LuaScripts.php");
    let controller = include_str!("../../../../test/fixtures/oss/aspnetcore-ValueController.cs");
    let unit = include_str!("../../../../test/fixtures/oss/doctrine-UnitOfWork.php");
    let utils = include_str!("../../../../test/fixtures/oss/hls-Class-Utils.hs");
    for (language, source, line, count) in [
        ("csharp", controller, 23, 7),
        ("php", unit, 1056, 17),
        ("php", script, 80, 2),
        ("haskell", utils, 32, 16),
    ] {
        let f = function_at(language, source, line);
        assert_eq!(f["halstead"]["totalOperands"], count, "{language}");
    }
}

#[test]
fn halstead_keeps_multiline_literals_as_one_token() {
    let translator = include_str!("../../../../test/fixtures/oss/symfony-Translator.php");
    let lines = crate::lint::LineIndex::new(translator);
    let tokens = halstead_tokens("php", translator);
    let covering: Vec<_> = tokens
        .iter()
        .filter(|t| (310..=319).contains(&lines.position(t.range.end).line))
        .map(|t| lines.position(t.range.start).line)
        .collect();
    assert_eq!(covering, [309]);
    let source =
        include_str!("../../../../test/fixtures/oss/langchain4j-ExpandingQueryTransformer.java");
    let lines = crate::lint::LineIndex::new(source);
    let spans: Vec<_> = halstead_tokens("java", source)
        .iter()
        .map(|token| {
            (
                lines.position(token.range.start).line,
                lines.position(token.range.end).line,
            )
        })
        .filter(|(start, _)| (43..=50).contains(start))
        .collect();
    assert_eq!(spans, [(43, 50)]);
}

#[test]
fn halstead_counts_named_operator_leaves_and_hidden_member_access() {
    let batch = include_str!("../../../../test/fixtures/oss/laravel-SkipIfBatchCancelled.php");
    let events = include_str!("../../../../test/fixtures/oss/dart-watcher-event_tree.dart");
    let point = include_str!("../../../../test/fixtures/oss/dotnet-Point.cs");
    let algorithms = include_str!("../../../../test/fixtures/oss/dart-collection-algorithms.dart");
    let zip = include_str!("../../../../test/fixtures/oss/dart-async-stream_zip.dart");
    let stream = include_str!(
        "../../../../test/fixtures/oss/dart-async-stream_subscription_transformer.dart"
    );
    for (language, source, line, count) in [
        ("csharp", point, 151, 2),
        ("php", batch, 14, 9),
        ("dart", events, 50, 3),
        ("dart", algorithms, 78, 3),
        ("dart", zip, 61, 10),
        ("dart", zip, 68, 10),
        ("dart", zip, 107, 8),
        ("dart", stream, 66, 3),
        ("dart", stream, 76, 2),
    ] {
        let f = function_at(language, source, line);
        assert_eq!(
            f["halstead"]["totalOperators"], count,
            "{language} line {line}"
        );
    }
}

#[test]
fn halstead_includes_control_flow_and_operator_tokens() {
    for (name, words) in [
        (
            "oauth2-deviceauth.go",
            &[
                (144, "defer"),
                (168, "defer"),
                (170, "select"),
                (192, "fallthrough"),
            ][..],
        ),
        ("time-macros-string.rs", &[(40, "loop"), (64, "loop")][..]),
        (
            "fileutils-fileutils.rb",
            &[(790, "next"), (2038, "retry"), (2214, "rescue")][..],
        ),
        ("ruby-subclass_compatible.rb", &[(324, "ensure")][..]),
        (
            "puppet-tree_iterators.rb",
            &[(165, "redo"), (167, "redo")][..],
        ),
        ("symfony-HttpKernel.php", &[(197, ".=")][..]),
        ("doctrine-UnitOfWork.php", &[(720, "elseif")][..]),
        ("dart-collection-algorithms.dart", &[(638, "~/")][..]),
        ("dart-async-stream_zip.dart", &[(93, "rethrow")][..]),
        ("codeigniter-Migration.php", &[(314, "<>")][..]),
        ("zig-SplitMix64.zig", &[(15, "+%="), (18, "*%")][..]),
        ("zig-parse_float-common.zig", &[(69, "+%"), (70, "-%")][..]),
        (
            "zig-link-riscv.zig",
            &[(7, "-|"), (21, "+|="), (22, "-|=")][..],
        ),
        ("zig-sbrk_allocator.zig", &[(50, "+|")][..]),
        (
            "zig-json-static.zig",
            &[
                (103, "errdefer"),
                (105, "errdefer"),
                (159, "errdefer"),
                (161, "errdefer"),
                (304, ".?"),
                (488, ".?"),
            ][..],
        ),
    ] {
        let language = crate::detect::detect(name).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/oss");
        let source = std::fs::read_to_string(dir.join(name)).unwrap();
        let tokens = halstead_tokens(language, &source);
        let lines = crate::lint::LineIndex::new(&source);
        for &(line, word) in words {
            assert!(
                tokens.iter().any(|t| &source[t.range.clone()] == word
                    && lines.position(t.range.start).line == line),
                "{name}:{line}: {word}"
            );
        }
    }
}

fn halstead_tokens(language: &str, source: &str) -> Vec<super::halstead::Token> {
    let (spec, tree) = crate::parse::parse(language, source).unwrap();
    super::scan(
        source,
        tree.unwrap().root_node(),
        spec.profile.unwrap(),
        &|_| 0,
        &[],
        super::ScanMode::Single(Detail::Detailed),
    )
    .tokens
}
