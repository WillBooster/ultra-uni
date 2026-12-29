use std::collections::BTreeMap;

use ultra_uni::clones::{CloneOptions, CloneSource, find_clones};
use ultra_uni::{Detail, detect_language, measure_source, measure_source_with_clones};

#[test]
fn reads_native_metrics_at_each_detail_level() {
    let language = detect_language("src/app.ts").unwrap();
    let source = "export function double(x: number) { return x * 2; }";
    let summary = measure_source(&language, source, Detail::Summary).unwrap();
    assert!(summary.lines.is_none());
    let totals = summary.complexity.unwrap();
    assert_eq!(totals.function_count, 1);
    assert!(totals.functions.is_none());

    let full = measure_source(&language, source, Detail::Full).unwrap();
    assert_eq!(full.lines.unwrap().code, 1);
    let functions = full.complexity.unwrap().functions.unwrap();
    assert!(functions[0].details.is_none());

    let detailed = measure_source(&language, source, Detail::Detailed).unwrap();
    assert_eq!(detailed.code_line_numbers.unwrap(), [1]);
    let metrics = detailed.complexity.unwrap();
    assert_eq!(metrics.ncss, totals.ncss);
    let functions = metrics.functions.unwrap();
    let details = functions[0].details.as_ref().unwrap();
    assert_eq!(details.node_type.as_ref(), "function_declaration");
    assert_eq!(details.name.as_deref(), Some("double"));
    assert_eq!(details.parameter_count, 1);
}

#[test]
fn combined_measurement_compares_written_code_even_in_inactive_arms() {
    let function = "int f(int x) { if (x) return 1; return 0; }";
    for (source, line, count, ignored) in [
        (function.to_owned(), 1, 1, false),
        (format!("#if 0\n{function}\n#endif\n"), 2, 0, false),
        (format!("#if 1 / 0\n{function}\n#endif\n"), 2, 1, true),
    ] {
        let (metrics, clones) = measure_source_with_clones("c", &source).unwrap();
        assert_eq!(metrics.directives_ignored, ignored);
        assert_eq!(metrics.complexity.unwrap().function_count, count);
        let sources = BTreeMap::from([
            ("a.c".to_owned(), clones),
            ("b.c".to_owned(), CloneSource::read("c", function).unwrap()),
        ]);
        let options = CloneOptions {
            min_tokens: 10,
            ..CloneOptions::default()
        };
        let groups = find_clones(&sources, options).unwrap();
        assert_eq!(groups[0].copies[0].line_numbers, [line]);
    }
}

#[test]
fn unsupported_languages_return_native_errors() {
    for detail in [Detail::Summary, Detail::Full, Detail::Detailed] {
        assert_eq!(
            measure_source("unknown", "", detail).err().as_deref(),
            Some("Unsupported language: unknown")
        );
    }
}

#[test]
fn functions_have_the_names_and_owners_that_the_code_around_them_gives() {
    let cases: &[(&str, &str, &[(Option<&str>, Option<&str>)])] = &[
        (
            "a.ts",
            "class Rules { decide() {} check = () => 1 }
             class App { constructor() { this.on = () => {}; this.events = { open() {} }; run(function () { this.off = () => {}; }); } }
             const load = async () => {};
             const api = { admin: { load() {}, 'x': () => 1 } };
             items.map((item) => item);
             const Row = React.memo(() => null);
             exports.run = function () {};
             Rules.prototype.reset = function () {};
             Rules.prototype = { clear() {} };
             handlers['save'] = () => {};
             handlers[key] = () => {};
             const Cell = memo(() => null, (a, b) => a === b);
             let onError = given || (() => null);
             const Page = function Inner() {};
             module.exports = Math.trunc || function trunc() {};
             const log = debug ? () => 1 : noop;
             const cases = { 'edited in place': () => 1 };
             const views = Object.freeze({ link() {} });
             Rules.prototype[Symbol.iterator] = function () {};
             handlers[keys.save] = () => {};
             namespace N { function F() {} }
             const onClick = useCallback(() => {}, []);
             make().ws = { o() {} };",
            &[
                (Some("Rules"), Some("decide")),
                (Some("Rules"), Some("check")),
 (Some("App"), Some("constructor")),
 (None, Some("on")), (Some("this.events"), Some("open")),
 (None, None),
 (None, Some("off")),
                (None, Some("load")),
                (Some("api.admin"), Some("load")),
                (Some("api.admin"), Some("x")),
                (None, None),
                (None, Some("Row")),
                (None, Some("run")),
                (None, Some("reset")),
                (Some("Rules.prototype"), Some("clear")),
                (None, Some("save")),
                (None, None),
                (None, Some("Cell")),
                (None, None),
                (None, None),
                (None, Some("Page")), (None, Some("trunc")), (None, None), (Some("cases"), Some("edited in place")), (None, Some("link")), (None, Some("[Symbol.iterator]")), (None, None),
                (Some("N"), Some("F")),
                (None, Some("onClick")),
                (None, Some("o")),
            ],
        ),
        (
            "a.go",
            "package a\nfunc (r *Rules[T]) Decide() {}\nfunc Run() { f := func() {}; f() }\nvar c = Command{Go: func() {}}\nvar m = map[string]func(){\"x y\": func() {}, `a.*`: func() {}}
             var g, h = 1, func() {}\nfunc Set() { i, s.j = func() {}, (func() {}) }",
            &[
                (Some("Rules"), Some("Decide")),
                (None, Some("Run")),
                (None, Some("f")),
                (None, Some("Go")),
                (None, Some("x y")), (None, Some("a.*")),
                (None, Some("h")), (None, Some("Set")), (None, Some("i")), (None, Some("j")),
            ],
        ),
        (
            "a.php",
            "<?php $a = ['a.*' => function () {}, function () {}];",
            &[(None, Some("a.*")), (None, None)],
        ),
        (
            "A.java",
            "class A { void f() { this.g = () -> {}; b.h = () -> {}; } Runnable i = (Runnable) () -> {}; }",
            &[
                (Some("A"), Some("f")),
                (None, Some("g")),
                (None, Some("h")), (Some("A"), Some("i")),
            ],
        ),
        (
            "a.rs",
            "impl<T> Rules<T> { fn decide(&self) { let f = |x: u32| x; self.g = || 1; } }\nmod m { fn run() {} }",
            &[
                (Some("Rules"), Some("decide")),
                (None, Some("f")),
                (None, Some("g")),
                (Some("m"), Some("run")),
            ],
        ),
        (
            "a.cpp",
            "void ns::Rules::decide() {}\ntemplate <class T> void Outer<T>::Inner<T>::run() {}\nclass Rules { void run() {} };
             template <> struct fmt::formatter<Foo> { int parse() { return 1; } };
             struct Outer<T>::Inner { void a() {} };
             void A<T>::template B<T>::e() {}
             void f() { a->b = [](){}; h[\"x\"] = [](){}; }
             void (*Rules::cc)() = [](){}; void g() { auto&& i = [] {}; }
             std::function<void()> Rules::cb = [](){};
             namespace app { void Panel::init() { this->onClick = []() {}; } }",
            &[
                (Some("ns::Rules"), Some("decide")),
                (Some("Outer::Inner"), Some("run")),
                (Some("Rules"), Some("run")),
                (Some("fmt::formatter"), Some("parse")),
                (Some("Outer::Inner"), Some("a")),
                (Some("A::B"), Some("e")),
                (None, Some("f")),
                (None, Some("b")),
                (None, Some("x")),
                (Some("Rules"), Some("cc")),
                (None, Some("g")),
                (None, Some("i")),
                (Some("Rules"), Some("cb")),
                (Some("Panel"), Some("init")),
                (None, Some("onClick")),
            ],
        ),
        (
            "A.cs",
            "class Rules { int Size { get { this.e = () => 1; return 1; } } int this[int i] { get => 1; } void Run() { this.a = () => 1; b.c = () => 1; d[\"x\"] = () => 1; } }",
            &[
                (Some("Rules.Size"), Some("get")),
                (None, Some("e")),
                (Some("Rules.this"), Some("get")),
                (Some("Rules"), Some("Run")),
                (None, Some("a")),
                (None, Some("c")),
                (None, Some("x")),
            ],
        ),
        (
            "a.kt",
            "class A { fun f() { this.a = { }; b.c = { }; b?.c = { }; d[\"x\"] = { } } }",
            &[
                (Some("A"), Some("f")),
                (None, Some("a")),
                (None, Some("c")),
                (None, Some("c")),
                (None, Some("x")),
            ],
        ),
        (
            "b.dart",
            "class A { A() : b = (() {}); A.c(d) : this.e = ((x) => x); }",
            &[
                (Some("A"), Some("b")),
                (Some("A"), Some("e")),
            ],
        ),
        (
            "b.zig",
            "const a = .{ .b = struct { fn c() void {} } };",
            &[(Some("b"), Some("c"))],
        ),
        (
            "b.cpp",
            "struct A { F a = [] {}; static inline auto b = [](int) {}; static void (*h)(int) = [](int) {}; A(F c = [] {}); void f(F d = [] {}); void g(F e = [] {}) {} };",
            &[(Some("A"), Some("a")), (Some("A"), Some("b")), (Some("A"), Some("h")), (None, Some("c")), (None, Some("d")), (Some("A"), Some("g")), (None, Some("e"))],
        ),
        (
            "c.kt",
            "class A(@X(1) private val a: () -> Unit = {}, b: () -> Int = { 1 }, var c: F = { 1 }) { fun d(e: () -> Unit = {}, f: F) {} }",
            &[
                (Some("A"), Some("a")),
                (None, Some("b")),
                (Some("A"), Some("c")),
                (Some("A"), Some("d")),
                (None, Some("e")),
            ],
        ),
        (
            "b.kt",
            "class A {\n  private val f: (B) -> B = { it }\n  val String.g: Int get() = 1\n  override var h = 1\n    private set(v) { field = v }\n  val (i, j) = { 1 }\n  val k by lazy { 1 }\n}\nval l get() = 1\n",
            &[
                (Some("A"), Some("f")),
                (Some("A.g"), Some("get")),
                (Some("A.h"), Some("set")),
                (None, None),
                (None, None),
                (Some("l"), Some("get")),
            ],
        ),
        (
            "b.php",
            "<?php class A { public string $b { get => 1; } function __construct(public string $c { get => 1; }) {} }",
            &[
                (Some("A.b"), Some("get")),
                (Some("A"), Some("__construct")),
                (Some("A.c"), Some("get")),
            ],
        ),
        (
            "c.rb",
            "module M\n  A = Struct.new(:a) do\n    def b; end\n  end\n  C = ::Class.new(D) { def e; self.f = -> {}; end }\n  g = h.new do\n    def i; end\n  end\nend\n",
            &[
                (None, None),
                (None, Some("b")),
                (None, None),
                (None, Some("e")),
                (None, Some("f")),
                (None, None),
                (None, Some("i")),
            ],
        ),
        (
            "a.dart",
            "class A { void f() { this.a = () {}; b.c = () {}; b?.c = () {}; d['x'] = () {}; e..g = () {}..['h'] = () {}; T()?..i = () {}; run(j: k..l = () {}); } }",
            &[
                (Some("A"), Some("f")),
                (None, Some("a")),
                (None, Some("c")),
                (None, Some("c")),
                (None, Some("x")),
                (None, Some("g")),
                (None, Some("h")),
                (None, Some("i")),
                (None, Some("l")),
            ],
        ),
        (
            "b.php",
            "<?php namespace App; class A { function f() { $this->a = fn() => 1; B::$c = fn() => 1; self::$d = fn() => 1; $e['x'] = fn() => 1; } } function g() {}",
            &[
                (Some("A"), Some("f")),
                (None, Some("a")),
                (None, Some("$c")),
                (None, Some("$d")),
                (None, Some("x")),
                (None, Some("g")),
            ],
        ),
        (
            "b.rb",
            "class A\n  def f\n    self.a = -> {}\n    B::C.d.e = -> {}\n    g&.h = -> {}\n    i['x'] = -> {}\n    j = lambda { |a| a }\n    k.l = proc do 1 end\n    self.o.p = -> {}\n    m = proc() { 1 }\n    n = o.map { 1 }\n  end\nend\n",
            &[
                (Some("A"), Some("f")),
                (None, Some("a")),
                (None, Some("e")),
                (None, Some("h")),
                (None, Some("x")),
                (None, Some("j")),
                (None, Some("l")),
                (None, Some("p")),
                (None, Some("m")),
                (None, None),
            ],
        ),
        (
            "a.py",
            "class Rules:\n    def decide(self): pass\nhandlers['save'] = lambda: 1\nf = (lambda: 1) if x else None\nitems.sort(key=lambda item: item)\n",
            &[
                (Some("Rules"), Some("decide")),
                (None, Some("save")), (None, None),
                (None, None),
            ],
        ),
        (
            "a.hs",
            "module A where\nrun = \\x -> x\ninstance Functor [] where\n  fmap f x = x\ninstance Show T where\n  show = \\x -> x\n",
            &[(None, Some("run")), (Some("Functor []"), Some("fmap")), (Some("Show T"), Some("show")),],
        ),
        (
            "a.rb",
            "module M\n  def self.run; end\nend\ndef Rules.decide; end\nH = { :save => ->(x) { x }, :'g h' => ->(x) { x }, load: ->(x) { x } }\nmodule N\n  class << self\n    def f; self.g = -> {}; end\n  end\n  class << @@h\n    def i; end\n  end\n  class << j(1)\n    def k; end\n  end\nend\n",
            &[(Some("M"), Some("run")), (Some("Rules"), Some("decide")), (None, Some("save")), (None, Some("g h")), (None, Some("load")), (Some("N"), Some("f")), (None, Some("g")), (Some("@@h"), Some("i")), (None, Some("k")),],
        ),
    ];
    for &(path, source, expected) in cases {
        let language = detect_language(path).unwrap();
        let metrics = measure_source(&language, source, Detail::Detailed).unwrap();
        let functions = metrics.complexity.unwrap().functions.unwrap();
        let names: Vec<_> = (functions.iter())
            .map(|function| {
                let details = function.details.as_ref().unwrap();
                (details.container_name.as_deref(), details.name.as_deref())
            })
            .collect();
        assert_eq!(names, expected, "{path}");
    }
}

#[test]
fn functions_keep_their_names_in_casts_but_not_among_several_values() {
    let named = Some("f");
    for (path, source, expected) in [
        ("a.ts", "f = <F>(() => 1);", named),
        ("a.ts", "f = (() => 1) as unknown as F;", named),
        ("a.ts", "f = c ? () => 1 : null;", None),
        ("a.ts", "f = c ?? (() => 1);", None),
        ("a.dart", "void g() { f = (() {}) as F; }", named),
        ("a.dart", "void g() { f = c ?? () {}; }", None),
        ("A.cs", "class A { void G() { f = (F)(() => 1); } }", named),
        (
            "A.cs",
            "class A { void G() { f = (() => 1) as F; } }",
            named,
        ),
        (
            "A.java",
            "class A { void g() { f = (F) (() -> 1); } }",
            named,
        ),
        ("a.kt", "fun g() { f = { 1 } as F }", named),
        ("a.kt", "fun g() { f = c ?: { 1 } }", None),
        ("a.rb", "f = (-> { 1 })", named),
        ("a.rb", "f = c || -> { 1 }", None),
        ("a.cpp", "void g() { f = static_cast<F>([](){}); }", named),
        ("a.rs", "fn g() { let f = (|| 1) as F; }", named),
        ("a.rs", "fn g() { let f = &mut |a| a; }", named),
        ("a.rs", "fn g() { h(&mut |a| a); }", None),
        ("a.rs", "fn g() { h(A { f: &mut |a| a }); }", named),
        ("a.rs", "fn g() { (|| 1).f; }", None),
        ("a.cpp", "A a = { .f = [](){} };", named),
        ("a.cpp", "A a = { .b.f = [](){} };", named),
        ("a.cpp", "A a = { [0] = [](){} };", None),
        ("a.py", "f = (lambda: 1)", named),
        ("a.py", "f = d if c else (lambda: 1)", None),
        ("a.py", "a, f = 1, lambda: 1", named),
        ("a.py", "f = 1, lambda: 1", None),
    ] {
        let language = detect_language(path).unwrap();
        let metrics = measure_source(&language, &format!("{source}\n"), Detail::Detailed).unwrap();
        let functions = metrics.complexity.unwrap().functions.unwrap();
        let function = functions.last().unwrap().details.as_ref().unwrap();
        assert_eq!(function.name.as_deref(), expected, "{source}");
    }
}

#[test]
fn lambdas_in_real_declarations_have_names() {
    for (language, source, owner, name) in [
        (
            "typescript",
            include_str!("../../../test/fixtures/oss/modernmen-useErrorHandling.ts"),
            Some("safeArrayOps"),
            "find",
        ),
        (
            "typescript",
            include_str!("../../../test/fixtures/oss/modernmen-useErrorHandling.ts"),
            Some("createError"),
            "validation",
        ),
        (
            "zig",
            include_str!("../../../test/fixtures/oss/wraith-Keysym.zig"),
            Some("Keysym"),
            "isModifier",
        ),
        (
            "kotlin",
            include_str!("../../../test/fixtures/oss/LockscreenWidgets-MainPageButton.kt"),
            Some("MainPageButton"),
            "dependency",
        ),
        (
            "cpp",
            include_str!("../../../test/fixtures/oss/satori-handles.hpp"),
            Some("HandleCB"),
            "onClose",
        ),
        (
            "cpp",
            include_str!("../../../test/fixtures/oss/filament-ShaderMinifier.cpp"),
            None,
            "compare",
        ),
    ] {
        let metrics = measure_source(language, source, Detail::Detailed).unwrap();
        let functions = metrics.complexity.unwrap().functions.unwrap();
        let is_found = (functions.iter())
            .filter_map(|function| function.details.as_ref())
            .any(|details| {
                details.name.as_deref() == Some(name) && details.container_name.as_deref() == owner
            });
        assert!(is_found, "{name}");
    }
}

#[test]
fn functions_in_a_parallel_assignment_have_the_names_at_their_positions() {
    let source = include_str!("../../../test/fixtures/oss/etcd-stm.go");
    let metrics = measure_source("go", source, Detail::Detailed).unwrap();
    let functions = metrics.complexity.unwrap().functions.unwrap();
    let names: Vec<_> = (functions.iter())
        .filter(|function| function.start.line == 158)
        .map(|function| function.details.as_ref().unwrap().name.as_deref())
        .collect();
    assert_eq!(names, [Some("lock"), Some("unlock")]);
}

#[test]
fn functions_that_share_long_code_around_them_are_named_in_linear_time() {
    let comments = "/**/ ".repeat(64_000);
    let functions = "func() {}, ".repeat(16_000);
    let names = "a, ".repeat(16_000);
    let owner = |start: &str, member: &str| {
        let start = start.replace('~', &comments);
        format!("{start} {{ {} }}", member.repeat(16_000))
    };
    let wrappers = "(".repeat(500) + &format!("({}", "/**/ ".repeat(1_000)).repeat(500);
    for (language, source) in [
        (
            "kotlin",
            format!(
                "fun f({comments} {}) {{}}",
                "a: F = /**/ {}, ".repeat(16_000)
            ),
        ),
        (
            "typescript",
            format!(
                "const a = memo({comments} () => {{}}, {});",
                "() => {}, ".repeat(16_000)
            ),
        ),
        (
            "go",
            format!("package p\nfunc f() {{ {names} a := {functions} func() {{}} }}"),
        ),
        (
            "go",
            format!("package p\nvar a = {comments} {functions} func() {{}}"),
        ),
        ("typescript", owner("class ~ A", "m() {} ")),
        ("typescript", owner("const A = ~", "m: () => 1, ")),
        (
            "typescript",
            owner(&format!("const A = {wrappers}"), "m() {}, ") + &")".repeat(1_000),
        ),
        (
            "typescript",
            owner(&"a".repeat(1_000_000), "") + &owner("; a = ~ class", "m() {} "),
        ),
        (
            "typescript",
            owner(
                &format!("a{}[Symbol.iterator] =", " ".repeat(4_000_000)),
                "m() {}, ",
            ),
        ),
        ("cpp", owner("namespace ~ A", "void m() {} ")),
        (
            "cpp",
            owner(&format!("struct {}A", "a::".repeat(8_000)), "void m() {} "),
        ),
        ("rust", owner("impl ~ A", "fn m() {} ")),
        ("java", owner("record A ~ (int a)", "A {} ")),
        (
            "csharp",
            format!(
                "class A {{ {} }}",
                owner(
                    &format!("int this[{} int b]", "int a, ".repeat(16_000)),
                    "get { return 1; } "
                )
            ),
        ),
    ] {
        let start = std::time::Instant::now();
        measure_source(language, &source, Detail::Detailed).unwrap();
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_secs() < 30,
            "{language} {elapsed:?} {:.60}",
            source
        );
    }
}
