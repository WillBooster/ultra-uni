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
