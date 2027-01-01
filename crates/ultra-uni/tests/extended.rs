use ultra_uni::extended::measure_extended_source;

#[test]
fn counts_reads_through_binding_patterns_and_aliases() {
    for (language, source, reads) in [
        (
            "csharp",
            include_str!("../../../test/fixtures/oss/benchmarkdotnet-ScottPlotExporter.cs"),
            &[(81, 42)][..],
        ),
        (
            "csharp",
            include_str!("../../../test/fixtures/oss/humanizer-FractionalizeExtensions.cs"),
            &[(82, 60)],
        ),
        (
            "ruby",
            include_str!("../../../test/fixtures/oss/fileutils-fileutils.rb"),
            &[(1690, 33)],
        ),
        (
            "csharp",
            include_str!("../../../test/fixtures/oss/dotnet-Point.cs"),
            &[(63, 0), (64, 1)][..],
        ),
        (
            "csharp",
            include_str!("../../../test/fixtures/oss/newtonsoft-json-JArray.cs"),
            &[(290, 1), (291, 2)],
        ),
        (
            "python",
            include_str!("../../../test/fixtures/oss/django-basehttp.py"),
            &[(479, 4)],
        ),
        (
            "python",
            include_str!("../../../test/fixtures/oss/django-management.py"),
            &[(65, 3)],
        ),
        (
            "python",
            include_str!("../../../test/fixtures/oss/scons-install.py"),
            &[(281, 29)],
        ),
        (
            "python",
            include_str!("../../../test/fixtures/oss/django-fields-json.py"),
            &[(521, 4), (804, 3)][..],
        ),
        (
            "python",
            include_str!("../../../test/fixtures/oss/pytest-approx.py"),
            &[(253, 11), (269, 13), (1123, 3)],
        ),
        (
            "python",
            include_str!("../../../test/fixtures/oss/pydantic-ai-image_codec.py"),
            &[(59, 4)],
        ),
        (
            "python",
            include_str!("../../../test/fixtures/oss/pydantic-ai-_mcp_apps.py"),
            &[(152, 9), (162, 2)],
        ),
        (
            "php",
            include_str!("../../../test/fixtures/oss/symfony-HttpKernel.php"),
            &[(69, 26), (280, 18)],
        ),
        (
            "rust",
            include_str!("../../../test/fixtures/oss/arrayvec-array_string.rs"),
            &[(88, 1), (178, 2), (230, 12)],
        ),
        (
            "rust",
            include_str!("../../../test/fixtures/oss/futures-read_until.rs"),
            &[(27, 18), (56, 6)],
        ),
        (
            "rust",
            include_str!("../../../test/fixtures/oss/futures-then.rs"),
            &[(80, 9)],
        ),
        (
            "tsx",
            include_str!("../../../test/fixtures/oss/strapi-CreateLocale.tsx"),
            &[(45, 7)],
        ),
        (
            "tsx",
            include_str!("../../../test/fixtures/oss/shadcn-ui-breadcrumb.tsx"),
            &[(33, 4)],
        ),
        (
            "tsx",
            include_str!("../../../test/fixtures/oss/shadcn-ui-form-tanstack-array.tsx"),
            &[(46, 31)],
        ),
        (
            "dart",
            include_str!("../../../test/fixtures/oss/dart-async-stream_zip.dart"),
            &[(20, 72)],
        ),
        (
            "dart",
            include_str!("../../../test/fixtures/oss/dart-equality.dart"),
            &[(95, 8)],
        ),
        (
            "dart",
            include_str!("../../../test/fixtures/oss/dart-pubspec.dart"),
            &[(125, 10), (300, 3)],
        ),
        (
            "go",
            include_str!("../../../test/fixtures/oss/go-errors.go"),
            &[(22, 28)],
        ),
        (
            "csharp",
            include_str!("../../../test/fixtures/oss/netcord-Message.cs"),
            &[(11, 6)],
        ),
        (
            "java",
            include_str!("../../../test/fixtures/oss/kafka-PropertiesUtils.java"),
            &[(41, 15), (75, 4)],
        ),
        (
            "ruby",
            include_str!("../../../test/fixtures/oss/anthropic-hash_of.rb"),
            &[(41, 5)],
        ),
        (
            "ruby",
            include_str!("../../../test/fixtures/oss/typeprof-text.rb"),
            &[(55, 24)],
        ),
        (
            "ruby",
            include_str!("../../../test/fixtures/oss/typeprof-messages.rb"),
            &[(153, 7), (172, 3)],
        ),
        (
            "ruby",
            include_str!("../../../test/fixtures/oss/advent-of-code-2023-2.rb"),
            &[(8, 4), (24, 2), (34, 3)],
        ),
        (
            "go",
            include_str!("../../../test/fixtures/oss/cadvisor-prometheus.go"),
            &[(2465, 3)],
        ),
        (
            "go",
            include_str!("../../../test/fixtures/oss/media-sort-search.go"),
            &[(32, 64)],
        ),
        (
            "go",
            include_str!("../../../test/fixtures/oss/projecteru2-field.go"),
            &[(60, 2)],
        ),
        (
            "java",
            include_str!("../../../test/fixtures/oss/spring-framework-AbstractBindingResult.java"),
            &[(168, 2)],
        ),
        (
            "haskell",
            include_str!("../../../test/fixtures/oss/constrained-monads-Constrained.hs"),
            &[
                (510, 3),
                (904, 2),
                (906, 2),
                (1158, 7),
                (1160, 5),
                (1529, 8),
                (1531, 1),
                (1532, 1),
            ],
        ),
        (
            "haskell",
            include_str!("../../../test/fixtures/oss/ghcide-bench-Main.hs"),
            &[(25, 10), (31, 10)],
        ),
        (
            "haskell",
            include_str!("../../../test/fixtures/oss/hls-Hlint.hs"),
            &[(217, 6), (410, 16), (430, 17), (462, 10), (474, 12)],
        ),
        (
            "haskell",
            include_str!("../../../test/fixtures/oss/hls-QualifyImportedNames.hs"),
            &[(192, 38)],
        ),
        (
            "haskell",
            include_str!("../../../test/fixtures/oss/plutus-IsData-TH.hs"),
            &[(174, 14)],
        ),
        (
            "haskell",
            include_str!("../../../test/fixtures/oss/sheaf-lang-Lambda.hs"),
            &[(245, 5), (256, 3)],
        ),
        (
            "java",
            include_str!("../../../test/fixtures/oss/bukkitbootstrap-Main.java"),
            &[(90, 11)],
        ),
        (
            "ruby",
            include_str!("../../../test/fixtures/oss/net-ftp.rb"),
            &[(1194, 5)],
        ),
        (
            "ruby",
            include_str!("../../../test/fixtures/oss/rubygems-specification.rb"),
            &[(956, 2)],
        ),
        (
            "kotlin",
            include_str!("../../../test/fixtures/oss/coroutines-TickerChannels.kt"),
            &[(57, 11)],
        ),
        (
            "kotlin",
            include_str!("../../../test/fixtures/oss/okio-FileSystem.kt"),
            &[(90, 6), (92, 3), (162, 6)],
        ),
        (
            "php",
            include_str!("../../../test/fixtures/oss/wordpress-block.php"),
            &[(19, 40)],
        ),
        (
            "cpp",
            include_str!("../../../test/fixtures/oss/bitcoin-url.cpp"),
            &[(13, 25)],
        ),
        (
            "cpp",
            include_str!("../../../test/fixtures/oss/bitcoin-coin.cpp"),
            &[(12, 11)],
        ),
        (
            "go",
            include_str!("../../../test/fixtures/oss/go-splice_linux.go"),
            &[(19, 19)],
        ),
        (
            "zig",
            include_str!("../../../test/fixtures/oss/zig-Fmt.zig"),
            &[(39, 24)],
        ),
        (
            "zig",
            include_str!("../../../test/fixtures/oss/zig-ecs-cache.zig"),
            &[(21, 4)],
        ),
    ] {
        let report = measure_extended_source(language, source).unwrap();
        let functions = report.metrics.complexity.unwrap().functions.unwrap();
        for &(line, expected) in reads {
            let index = functions.iter().position(|f| f.start.line == line).unwrap();
            assert_eq!(
                report.function_extras[index].dep_degree,
                Some(expected),
                "{language}:{line}"
            );
        }
    }
}

#[test]
fn treats_contextual_keywords_in_identifier_positions_as_names() {
    let source = include_str!("../../../test/fixtures/oss/pyright-types.ts");
    let report = measure_extended_source("typescript", source).unwrap();
    let functions = report
        .metrics
        .complexity
        .as_ref()
        .unwrap()
        .functions
        .as_ref()
        .unwrap();
    for (line, operands) in [(3473, 13), (3477, 12)] {
        let index = functions.iter().position(|f| f.start.line == line).unwrap();
        let extra = &report.function_extras[index];
        assert_eq!(extra.dep_degree, Some(4));
        assert_eq!(extra.halstead.total_operands, operands);
        let names = report.function_tokens(index).unwrap();
        assert_eq!(names.iter().filter(|&&symbol| symbol == -2).count(), 5);
    }
}

#[test]
fn normalizes_destructured_contextual_keywords_with_their_reads() {
    let source = include_str!("../../../test/fixtures/oss/excalidraw-Collab.tsx");
    let report = measure_extended_source("tsx", source).unwrap();
    let functions = report
        .metrics
        .complexity
        .as_ref()
        .unwrap()
        .functions
        .as_ref()
        .unwrap();
    let index = functions.iter().position(|f| f.start.line == 918).unwrap();
    let tokens = report.function_tokens(index).unwrap();
    assert_eq!((tokens[2], tokens[6]), (-1, -1));
}

#[test]
fn counts_language_specific_operators() {
    for (language, source, line, operators) in [
        (
            "javascript",
            include_str!("../../../test/fixtures/oss/formdata-FormData.js"),
            44,
            17,
        ),
        (
            "typescript",
            include_str!("../../../test/fixtures/oss/babel-asyncIterator.ts"),
            59,
            106,
        ),
        (
            "kotlin",
            include_str!("../../../test/fixtures/oss/kotlinx-io-WasmUtils.kt"),
            39,
            20,
        ),
        (
            "dart",
            include_str!("../../../test/fixtures/oss/dart-collection-algorithms.dart"),
            514,
            45,
        ),
        (
            "php",
            include_str!("../../../test/fixtures/oss/symfony-AppVariable.php"),
            86,
            8,
        ),
        (
            "zig",
            include_str!("../../../test/fixtures/oss/zig-riscv.zig"),
            36,
            16,
        ),
    ] {
        let report = measure_extended_source(language, source).unwrap();
        let functions = report.metrics.complexity.unwrap().functions.unwrap();
        let index = functions.iter().position(|f| f.start.line == line).unwrap();
        let extra = &report.function_extras[index];
        assert_eq!(extra.halstead.total_operators, operators, "{language}");
        if language == "zig" {
            assert_eq!(extra.dep_degree, Some(12));
        }
    }
}

#[test]
fn counts_no_operand_for_the_bitpack_layout_of_a_zig_container() {
    let source = include_str!("../../../test/fixtures/oss/zig-riscv.zig");
    let halstead = measure_extended_source("zig", source).unwrap().halstead;
    assert_eq!(
        (halstead.total_operands, halstead.distinct_operands),
        (426, 122)
    );
}

#[test]
fn counts_nameof_as_an_operator_in_csharp() {
    let source = include_str!("../../../test/fixtures/oss/benchmarkdotnet-ScottPlotExporter.cs");
    let report = measure_extended_source("csharp", source).unwrap();
    let functions = report.metrics.complexity.unwrap().functions.unwrap();
    let index = functions.iter().position(|f| f.start.line == 24).unwrap();
    let counts = &report.function_extras[index].halstead;
    assert_eq!((counts.total_operators, counts.total_operands), (2, 3));
}

#[test]
fn counts_a_cpp_duration_literal_as_one_operand() {
    let source = include_str!("../../../test/fixtures/oss/bitcoin-time.cpp");
    let report = measure_extended_source("cpp", source).unwrap();
    let functions = report.metrics.complexity.unwrap().functions.unwrap();
    let index = functions.iter().position(|f| f.start.line == 83).unwrap();
    assert_eq!(report.function_extras[index].halstead.total_operands, 8);
}

#[test]
fn counts_sized_and_deduced_types_by_spelling() {
    let c = include_str!("../../../test/fixtures/oss/curl-nonblock.c");
    let report = measure_extended_source("c", c).unwrap();
    let operands = &report.function_extras[0].halstead;
    assert_eq!(
        (operands.total_operands, operands.distinct_operands),
        (69, 28)
    );

    let cpp = include_str!("../../../test/fixtures/oss/bitcoin-url.cpp");
    let report = measure_extended_source("cpp", cpp).unwrap();
    let operands = &report.function_extras[1].halstead;
    assert_eq!(
        (operands.total_operands, operands.distinct_operands),
        (58, 29)
    );
}

#[test]
fn counts_multiword_comparisons_as_single_operators() {
    let source = include_str!("../../../test/fixtures/oss/pytest-approx.py");
    let report = measure_extended_source("python", source).unwrap();
    let functions = report.metrics.complexity.unwrap().functions.unwrap();
    for (line, expected) in [(409, 9), (492, 21)] {
        let index = functions.iter().position(|f| f.start.line == line).unwrap();
        assert_eq!(
            report.function_extras[index].halstead.total_operators,
            expected
        );
    }
}

#[test]
fn counts_operators_operands_and_repeated_uses() {
    let report = measure_extended_source("javascript", "function f(x) { return x + x; }").unwrap();
    let file = report.halstead;
    assert_eq!((file.distinct_operators, file.total_operators), (2, 2));
    assert_eq!((file.distinct_operands, file.total_operands), (2, 4));
    assert_eq!((file.vocabulary, file.length), (4, 6));
    assert_eq!(
        (file.volume, file.difficulty, file.effort),
        (12.0, 2.0, 24.0)
    );
    let f = &report.function_extras[0];
    assert_eq!(f.halstead.volume, file.volume);
    assert_eq!(f.dep_degree, Some(2));
}

#[test]
fn reports_halstead_and_available_dependency_counts() {
    for (language, source) in [
        ("c", "int add(int x,int y){int z=x+y;return z;}"),
        ("cpp", "int add(int& x,int y){int z=x+y;return z;}"),
        (
            "csharp",
            "class C {int Add(int x,int y){int z=x+y;return z;}}",
        ),
        ("dart", "int add(int x,int y){final z=x+y;return z;}"),
        ("dunlin", "fn add(x:Nat,y:Nat)->Nat{let z=x+y;z}"),
        ("go", "package p\nfunc add(x,y int) int { z:=x+y;return z }"),
        ("haskell", "add x y = let z = x+y in z\n"),
        (
            "java",
            "class C {int add(int x,int y){int z=x+y;return z;}}",
        ),
        ("javascript", "function add(x,y){const z=x+y;return z;}"),
        ("kotlin", "fun add(x:Int,y:Int):Int{val z=x+y;return z}"),
        ("php", "<?php function add($x,$y) {$z=$x+$y;return $z;}"),
        ("python", "def add(x: int, y=0):\n  z = x+y\n  return z\n"),
        ("ruby", "def add(x,y)\n z=x+y\n z\nend"),
        ("rust", "fn add(x:i32,y:i32)->i32{let z=x+y;z}"),
        (
            "tsx",
            "const add=(x:number,y:number)=>{const z=x+y;return z;}",
        ),
        (
            "typescript",
            "function add(x:number,y:number){const z=x+y;return z;}",
        ),
        ("zig", "fn add(x:i32,y:i32) i32 { const z=x+y;return z; }"),
    ] {
        let report = measure_extended_source(language, source).unwrap();
        assert_eq!(report.function_extras.len(), 1, "{language}");
        let f = &report.function_extras[0];
        assert_eq!(f.dep_degree, Some(3), "{language}");
        assert!(f.halstead.total_operators > 0, "{language}");
        assert!(f.halstead.total_operands >= 6, "{language}");
    }
}

#[test]
fn counts_captures_only_for_an_enclosing_definition_and_discards_local_bindings() {
    let source = "function outer(a) { const f = b => b + a; return a + b; }";
    let report = measure_extended_source("javascript", source).unwrap();
    let [outer, inner] = report.function_extras.as_slice() else {
        panic!()
    };
    assert_eq!(outer.dep_degree, Some(3));
    assert_eq!(inner.dep_degree, Some(1));
    assert_eq!(outer.halstead.distinct_operands, 4);
    assert_eq!(inner.halstead.distinct_operands, 2);
    assert_eq!(inner.halstead.total_operands, 3);
    assert_eq!(inner.halstead.total_operators, 2);
}

#[test]
fn normalizes_names_within_each_function_and_literals_by_kind() {
    let source = "const label = '🦀'; function a(x){return x + 1;} function b(label){/* ↑ */ return label + 42;} function c(x){return y + 1;}";
    let report = measure_extended_source("javascript", source).unwrap();
    assert_eq!(report.function_tokens(0), report.function_tokens(1));
    assert_ne!(report.function_tokens(1), report.function_tokens(2));
    assert!(report.function_tokens(3).is_none());
}

#[test]
fn empty_measurements_have_no_nonfinite_values() {
    for (language, source) in [("python", "# comment"), ("text", "plain"), ("json", "{}")] {
        let report = measure_extended_source(language, source).unwrap();
        assert_eq!(report.halstead.effort, 0.0);
        assert!(report.function_extras.is_empty());
        assert!(report.tokens.is_empty());
    }
}

#[test]
fn compound_assignments_read_the_previous_value_and_plain_writes_do_not() {
    for (language, source) in [
        ("c", "int f(int x){x = 1; x += 2; return x;}"),
        ("javascript", "function f(x){x = 1; x += 2; return x;}"),
        ("python", "def f(x):\n x = 1\n x += 2\n return x"),
        (
            "go",
            "package p\nfunc f(x int) int {x = 1; x += 2; return x}",
        ),
        ("rust", "fn f(mut x: i32) -> i32 {x = 1; x += 2; x}"),
    ] {
        let report = measure_extended_source(language, source).unwrap();
        assert_eq!(report.function_extras[0].dep_degree, Some(2), "{language}");
    }
}

#[test]
fn counts_reads_in_both_surrogate_implementations() {
    let source = include_str!("../../../test/fixtures/oss/newtonsoft-json-StringUtils.cs");
    let report = measure_extended_source("csharp", source).unwrap();
    let functions = report.metrics.complexity.unwrap().functions.unwrap();
    for line in [288, 297] {
        let index = functions.iter().position(|f| f.start.line == line).unwrap();
        assert_eq!(report.function_extras[index].dep_degree, Some(3));
    }
}

#[test]
fn reads_feasible_branches_once_and_keeps_reported_function_order() {
    let source = "#if 0\nint dead(){ return 1; }\n#endif\nint f(int x){\n#if A\nreturn x + 1;\n#else\nreturn x - 1;\n#endif\n}\nint g(void){ return 0; }";
    let report = measure_extended_source("c", source).unwrap();
    let functions = report.metrics.complexity.unwrap().functions.unwrap();
    assert_eq!(functions.len(), 2);
    assert_eq!(report.function_extras.len(), 2);
    for (index, (name, reads, operands)) in [("f", 2, 8), ("g", 0, 4)].into_iter().enumerate() {
        let details = functions[index].details.as_ref().unwrap();
        assert_eq!(details.name.as_deref(), Some(name));
        let extra = &report.function_extras[index];
        assert_eq!(extra.dep_degree, Some(reads));
        assert_eq!(extra.halstead.total_operands, operands);
    }
    assert_eq!(report.halstead.total_operands, 12);
}

#[test]
fn distinguishes_optional_parameters_from_ternaries() {
    let source = "function pick(x?: number) { return x ? 1 : 0; }";
    let report = measure_extended_source("typescript", source).unwrap();
    assert_eq!(report.halstead.total_operators, 2);
    assert_eq!(report.function_extras[0].dep_degree, Some(1));
}

#[test]
fn separates_a_lambdas_single_parameter_from_its_capture() {
    let source = "class C { IntUnaryOperator offset(int by) { return n -> n + by; } }";
    let report = measure_extended_source("java", source).unwrap();
    assert_eq!(report.function_extras[0].dep_degree, Some(2));
    assert_eq!(report.function_extras[1].dep_degree, Some(1));
}
