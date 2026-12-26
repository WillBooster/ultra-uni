use super::*;

#[test]
fn uses_the_nearest_module_mode_for_relative_imports() {
    let files = [
        ("package.json", r#"{"type":"module"}"#),
        ("shared.ts", "export const score = 5"),
        ("lib/package.json", r#"{"type":"commonjs"}"#),
        (
            "lib/main.ts",
            "import { score } from '../shared'; export const n: number = score;",
        ),
        (
            "game.ts",
            "import { score } from './shared'; export const n: number = score;",
        ),
    ]
    .map(|(path, source)| (path.to_string(), source.to_string()))
    .into_iter()
    .collect();
    let node = check(&files, Options::default()).unwrap();
    assert!(node["lib/main.ts"].is_empty());
    assert_eq!(node["game.ts"][0].code, "TS2835");
    let bundled = check(
        &files,
        Options {
            module_resolution: ModuleResolution::Bundler,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(bundled.values().all(Vec::is_empty));
}

#[test]
fn shared_conditional_branches_do_not_expand_exponentially() {
    use std::fmt::Write;
    let mut source = "const value0 = { title: 'Hello' };\n".to_owned();
    for i in 0..1000 {
        writeln!(
            &mut source,
            "const value{} = Math.random() ? value{i} : value{i}; value{}.title;",
            i + 1,
            i + 1
        )
        .unwrap();
    }
    source.push_str("export const answer: string = 42;");
    let files = BTreeMap::from([("chain.ts".to_owned(), source)]);
    let results = check(&files, Options::default()).unwrap();
    let errors = &results["chain.ts"];
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "TS2322");
    assert_eq!(errors[0].start.line, 1002);
}

#[test]
fn diagnoses_suppressed_reads_and_calls_before_applying_directives() {
    let files = [
        (
            "lib.es5.d.ts",
            include_str!("../../../../../test/fixtures/oss/typescript-es5.d.ts"),
        ),
        (
            "lib.es2015.core.d.ts",
            include_str!("../../../../../test/fixtures/oss/typescript-es2015.core.d.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../../../../test/fixtures/oss/babel-setPrototypeOf.ts"),
        ),
        (
            "observable.ts",
            include_str!("../../../../../test/fixtures/oss/rxjs-observable-polyfill.ts"),
        ),
    ]
    .map(|(name, text)| (name.to_owned(), text.to_owned()))
    .into_iter()
    .collect();
    let project = Project::load(&files, Options::default()).unwrap();
    for (path, expected) in [
        ("helper.ts", [(5, 2630), (7, 2769)]),
        ("observable.ts", [(1209, 2454), (1211, 2454)]),
    ] {
        let lines = LineIndex::new(&files[path]);
        let issues = project.diagnose(project.paths[path]);
        for (line, code) in expected {
            assert!(
                issues
                    .iter()
                    .any(|issue| issue.code == code
                        && lines.position(issue.range.start).line == line),
                "{path} at {line} should have TS{code}"
            );
        }
    }
}
