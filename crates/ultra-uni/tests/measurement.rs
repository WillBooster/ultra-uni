use ultra_uni::{Detail, detect_language, measure_source};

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
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a.ts",
            "class Rules { decide() {} check = () => 1 }
             const load = async () => {};
             const api = { admin: { load() {}, 'x': () => 1 } };
             items.map((item) => item);
             const Row = React.memo(() => null);
             exports.run = function () {};
             Rules.prototype.reset = function () {};
             handlers['save'] = () => {};
             handlers[key] = () => {};",
            &[
                "Rules.decide",
                "Rules.check",
                "load",
                "api.admin.load",
                "api.admin.x",
                "?",
                "Row",
                "exports.run",
                "Rules.reset",
                "handlers.save",
                "?",
            ],
        ),
        (
            "a.go",
            "package a\nfunc (r *Rules[T]) Decide() {}\nfunc Run() { f := func() {}; f() }",
            &["Rules.Decide", "Run", "f"],
        ),
        (
            "a.rs",
            "impl<T> Rules<T> { fn decide(&self) { let f = |x: u32| x; } }\nmod m { fn run() {} }",
            &["Rules.decide", "f", "m.run"],
        ),
        (
            "a.cpp",
            "void ns::Rules::decide() {}\nclass Rules { void run() {} };",
            &["ns::Rules.decide", "Rules.run"],
        ),
        (
            "A.cs",
            "class Rules { int Size { get { return 1; } } void Run() { } }",
            &["Rules.Size.get", "Rules.Run"],
        ),
        (
            "a.py",
            "class Rules:\n    def decide(self): pass\nhandlers['save'] = lambda: 1\n",
            &["Rules.decide", "handlers.save"],
        ),
        (
            "a.rb",
            "module M\n  def self.run; end\nend\ndef Rules.decide; end\n",
            &["M.run", "Rules.decide"],
        ),
    ];
    for &(path, source, expected) in cases {
        let language = detect_language(path).unwrap();
        let metrics = measure_source(&language, source, Detail::Detailed).unwrap();
        let functions = metrics.complexity.unwrap().functions.unwrap();
        let names: Vec<String> = (functions.iter())
            .map(|function| {
                let details = function.details.as_ref().unwrap();
                let name = details.name.as_deref().unwrap_or("?");
                (details.container_name.as_deref())
                    .map_or(name.to_owned(), |owner| format!("{owner}.{name}"))
            })
            .collect();
        assert_eq!(names, expected, "{path}");
    }
}
