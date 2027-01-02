use std::collections::BTreeMap;

use super::{CloneGroup, CloneOptions, CloneSource, find_clones};

const TOTAL: &str = "export function total(items: Item[]) {
  let sum = 0;
  for (const item of items) {
    if (item.hidden) continue;
    sum += item.price * item.count;
  }
  log.debug(sum);
  return Math.round(sum * 100) / 100;
}
";

fn find(files: &[(&str, &str)]) -> Vec<CloneGroup> {
    find_with(files, CloneOptions::default())
}

fn find_with(files: &[(&str, &str)], options: CloneOptions) -> Vec<CloneGroup> {
    let sources: BTreeMap<_, _> = files
        .iter()
        .map(|&(path, source)| {
            let language = crate::detect_language(path).unwrap();
            let read = CloneSource::read(&language, source).unwrap();
            (path.to_owned(), read)
        })
        .collect();
    find_clones(&sources, options).unwrap()
}

/// The path, the first and last line, and the matching lines of each copy.
fn places(group: &CloneGroup) -> Vec<(&str, u32, u32, &[u32])> {
    let copies = group.copies.iter();
    copies
        .map(|copy| {
            let lines = copy.line_numbers.as_slice();
            (copy.path.as_str(), copy.start.line, copy.end.line, lines)
        })
        .collect()
}

#[test]
fn a_copy_with_renamed_variables_matches_across_files() {
    let renamed = TOTAL.replace("sum", "amount").replace("item", "entry");
    let renamed = format!("import {{ log }} from './log';\n{renamed}");
    let groups = find(&[("a.ts", TOTAL), ("b.ts", &renamed)]);
    assert_eq!(groups.len(), 1);
    let lines: Vec<u32> = (1..=9).collect();
    let shifted: Vec<u32> = (2..=10).collect();
    assert_eq!(
        places(&groups[0]),
        [("a.ts", 1, 9, &lines[..]), ("b.ts", 2, 10, &shifted[..])]
    );
    assert_eq!(groups[0].redundant_lines, 9);
}

#[test]
fn edited_statements_are_no_matching_lines_of_a_copy() {
    let edited = TOTAL.replace(
        "  log.debug(sum);\n",
        "  if (sum < 0) throw new RangeError('negative');\n",
    );
    let groups = find(&[("a.ts", &format!("{TOTAL}{edited}"))]);
    assert_eq!(groups.len(), 1);
    assert_eq!(
        places(&groups[0]),
        [
            ("a.ts", 1, 9, &[1, 2, 3, 4, 5, 6, 8, 9][..]),
            ("a.ts", 10, 18, &[10, 11, 12, 13, 14, 15, 17, 18][..])
        ]
    );
}

#[test]
fn an_edited_comparison_still_matches_the_same_fallback_and_logging() {
    let source = include_str!("../../../../test/fixtures/oss/excalidraw-common-utils.ts");
    let groups = find(&[("utils.ts", source)]);
    assert!(matches_lines(&groups, 779, 802));
}

#[test]
fn reindenting_a_field_group_keeps_the_copy() {
    let aria = include_str!("../../../../test/fixtures/oss/shadcn-ui-aria-field-input.tsx");
    let york = include_str!("../../../../test/fixtures/oss/shadcn-ui-new-york-field-input.tsx");
    let groups = find(&[("a.tsx", aria), ("b.tsx", york)]);
    assert!(matches_lines(&groups, 14, 15));
}

#[test]
fn dialogs_with_different_jsx_descriptions_still_match_after_transfer() {
    let source = include_str!("../../../../test/fixtures/oss/shadcn-ui-dialog.tsx");
    let data = CloneSource::read("tsx", source).unwrap().encode();
    let files = BTreeMap::from([("dialog.tsx".to_owned(), CloneSource::decode(&data).unwrap())]);
    let groups = find_clones(&files, CloneOptions::default()).unwrap();
    assert!(matches_lines(&groups, 54, 77));
}

#[test]
fn wrapping_different_multiline_queries_does_not_make_a_copy() {
    let source =
        include_str!("../../../../test/fixtures/oss/cloudflare-claude-managed-agents-storage.ts");
    let options = CloneOptions {
        min_tokens: 30,
        ..CloneOptions::default()
    };
    let groups = find_with(&[("storage.ts", source)], options);
    assert!(!matches_lines(&groups, 215, 620));
}

fn matches_lines(groups: &[CloneGroup], first: u32, second: u32) -> bool {
    groups.iter().any(|group| {
        let mut copies = group.copies.iter();
        copies.any(|copy| copy.line_numbers.contains(&first))
            && copies.any(|copy| copy.line_numbers.contains(&second))
    })
}

#[test]
fn a_gap_limit_counts_inserted_statement_tokens_in_either_copy() {
    let edited = TOTAL.replace("  log.debug", "  notify();\n  log.debug");
    for (a, b) in [(TOTAL, edited.as_str()), (edited.as_str(), TOTAL)] {
        for max_gap_tokens in [0, 2, 3] {
            let options = CloneOptions {
                max_gap_tokens,
                ..CloneOptions::default()
            };
            let groups = find_with(&[("a.ts", a), ("b.ts", b)], options);
            assert_eq!(groups.len(), usize::from(max_gap_tokens == 3));
        }
    }
}

#[test]
fn every_copy_of_one_piece_is_in_one_group() {
    let files = ["a.ts", "b.ts", "c.ts", "d.ts"].map(|path| (path, TOTAL));
    let groups = find(&files);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].copies.len(), 4);
    assert_eq!(groups[0].redundant_lines, 27);
}

#[test]
fn code_of_one_shape_with_other_names_and_values_is_no_copy() {
    let table = |prefix: &str| -> String {
        (0..40)
            .map(|index| format!("register('{prefix}{index}', {prefix}{index}Handler);\n"))
            .collect()
    };
    assert!(find(&[("a.ts", &table("a")), ("b.ts", &table("b"))]).is_empty());

    let count = |other: &str| {
        let options = CloneOptions {
            min_tokens: 5,
            ..CloneOptions::default()
        };
        let first = "register('a0', a0Handler);\n";
        find_with(&[("a.ts", first), ("b.ts", other)], options).len()
    };
    assert_eq!(count("register('a0', a0Handler);\n"), 1);
    assert_eq!(count("register('b0', b0Handler);\n"), 0);
}

#[test]
fn symbols_and_characters_are_values() {
    let modules = include_str!("../../../../test/fixtures/oss/fileutils-fileutils.rb");
    let groups = find(&[("a.rb", modules)]);
    // These differ in a symbol.
    let starts = [2655, 2678, 2702];
    assert!(groups.iter().any(|group| {
        starts.iter().all(|&line| {
            (group.copies.iter()).any(|copy| copy.start.line <= line && line <= copy.end.line)
        })
    }));

    // Its actions are described in lists of `key :name, 'id'`.
    let lists = include_str!("../../../../test/fixtures/oss/chaipcr-experiments_controller.rb");
    let copies = find(&[("a.rb", lists)]);
    let copies = copies.iter().flat_map(|group| &group.copies);
    assert!((copies.clone()).all(|copy| !(108..=143).contains(&copy.start.line)));

    let cases = |runes: &str| {
        let cases = runes
            .chars()
            .map(|rune| format!("\tif c == '{rune}' {{\n\t\treturn next(c)\n\t}}\n"));
        format!(
            "package a\n\nfunc f(c rune) int {{\n{}\treturn 0\n}}\n",
            cases.collect::<String>()
        )
    };
    assert!(
        find(&[
            ("a.go", &cases("abcdefghijk")),
            ("b.go", &cases("abcdefghijk"))
        ])
        .is_empty()
    );
}

#[test]
fn many_copies_are_found_in_bounded_time() {
    let source = TOTAL.repeat(3000);
    let groups = find(&[("a.ts", &source)]);
    assert_eq!(groups[0].copies.len(), 3000);
}

#[test]
fn similar_functions_in_a_row_are_one_group() {
    let source: String = (0..12)
        .map(|index| TOTAL.replace("total", &format!("total{index}")))
        .collect();
    let groups = find(&[("a.ts", &source)]);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].copies.len(), 12);
}

#[test]
fn a_copy_lists_only_lines_within_its_range() {
    let source = include_str!("../../../../test/fixtures/oss/jni-sys-lib.rs");
    let sources = BTreeMap::from([(
        "lib.rs".to_owned(),
        CloneSource::read("rust", source).unwrap(),
    )]);
    let groups = find_clones(&sources, CloneOptions::default()).unwrap();
    let copies = || groups.iter().flat_map(|group| &group.copies);
    // The matches of this copy were joined from overlapping runs.
    assert!(copies().any(|copy| copy.start.line == 200 && copy.line_numbers.contains(&293)));
    for copy in copies() {
        let lines = copy.start.line..=copy.end.line;
        assert!(copy.line_numbers.iter().all(|line| lines.contains(line)));
    }
}

#[test]
fn renamings_before_a_copy_do_not_hide_it() {
    let source = include_str!("../../../../test/fixtures/oss/vue-core-resolveType.ts");
    let groups = find(&[("resolveType.ts", source)]);
    let is_found = groups.iter().any(|group| {
        let starts: Vec<_> = group.copies.iter().map(|copy| copy.start.line).collect();
        starts == [746, 758]
    });
    assert!(is_found);
}

#[test]
fn dependencies_do_not_count_wherever_they_are() {
    let nested = include_str!("../../../../test/fixtures/oss/scons-install.py");
    let required = include_str!("../../../../test/fixtures/oss/webpack-syntax-core.js");
    let lazy = include_str!("../../../../test/fixtures/oss/node10-util.js");
    let chunk = include_str!("../../../../test/fixtures/oss/excalidraw-Collab.tsx");
    let runtime = include_str!("../../../../test/fixtures/oss/hono-jsx-runtime.ts");
    let cast = include_str!("../../../../test/fixtures/oss/browser-extension-compat-data-api.ts");
    let awaited = include_str!("../../../../test/fixtures/oss/etherpad-migrateDirtyDBtoRealDB.ts");
    let interpolated = include_str!("../../../../test/fixtures/oss/nextjs-devlow-describe.ts");
    let conditional = include_str!("../../../../test/fixtures/oss/google-api-php-Curl.php");
    let suppressed = include_str!("../../../../test/fixtures/oss/kirby-shopify-index.php");
    let headers = include_str!("../../../../test/fixtures/oss/sdl-zig-demo-main.zig");
    let builtin = include_str!("../../../../test/fixtures/oss/zig-encoder.zig");
    let autoload = include_str!("../../../../test/fixtures/oss/rails-application.rb");
    let derived = include_str!("../../../../test/fixtures/oss/rails-active_record.rb");
    let listed = include_str!("../../../../test/fixtures/oss/eri-tasks.rb");
    let modules = include_str!("../../../../test/fixtures/oss/serde-lib.rs");
    let attributed = include_str!("../../../../test/fixtures/oss/hono-vite.config.ts");
    let computed = include_str!("../../../../test/fixtures/oss/redmine-recurring-tasks-init.rb");
    let groups = find(&[
        ("install.py", nested),
        ("a.js", required),
        ("b.js", required),
        ("lazy/a.js", lazy),
        ("lazy/b.js", lazy),
        ("chunk/a.tsx", chunk),
        ("chunk/b.tsx", chunk),
        ("runtime/a.ts", runtime),
        ("runtime/b.ts", runtime),
        ("cast/a.ts", cast),
        ("cast/b.ts", cast),
        ("a.ts", awaited),
        ("b.ts", awaited),
        ("interpolated/a.ts", interpolated),
        ("interpolated/b.ts", interpolated),
        ("a.php", conditional),
        ("a/index.php", suppressed),
        ("b/index.php", suppressed),
        ("a/main.zig", headers),
        ("b/main.zig", headers),
        ("a.zig", builtin),
        ("b.zig", builtin),
        ("a.rb", autoload),
        ("b.rb", autoload),
        ("derived/a.rb", derived),
        ("derived/b.rb", derived),
        ("tasks/a.rb", listed),
        ("tasks/b.rb", listed),
        ("a.rs", modules),
        ("b.rs", modules),
        ("b.php", conditional),
        ("attributed/a.ts", attributed),
        ("attributed/b.ts", attributed),
        ("computed/a.rb", computed),
        ("computed/b.rb", computed),
    ]);
    let copies = || groups.iter().flat_map(|group| &group.copies);
    for (path, start, dependencies) in [
        ("install.py", 279, [283, 288].as_slice()),
        ("install.py", 316, &[320, 325]),
        ("a.js", 6, &[8, 9, 10]),
        ("a.ts", 28, &[27]),
        ("cast/a.ts", 46, &[47]),
        ("runtime/a.ts", 17, &[6, 7, 8]),
        ("chunk/a.tsx", 640, &[642, 643, 644]),
        ("lazy/a.js", 1459, &[1460, 1461]),
        ("interpolated/a.ts", 33, &[30, 32]),
        ("a.php", 24, &[25]),
        ("a/index.php", 12, &[3, 5, 7, 8, 9, 10]),
        ("a/main.zig", 6, &[1, 2, 3, 4]),
        ("a.zig", 38, &[38, 40, 41, 42, 43]),
        ("a.rb", 65, &[66, 67, 68, 69, 70, 71, 72]),
        ("derived/a.rb", 200, &[47, 84, 85, 86, 87, 88, 89, 90, 91]),
        ("tasks/a.rb", 3, &[8]),
        ("a.rs", 200, &[175, 180, 260]),
        ("attributed/a.ts", 106, &[104, 105]),
        ("computed/a.rb", 3, &[1]),
    ] {
        let copy = copies()
            .find(|copy| copy.path == path && copy.start.line <= start && copy.end.line > start + 9)
            .unwrap();
        assert!(copy.line_numbers.len() > 9);
        for line in dependencies {
            assert!(!copy.line_numbers.contains(line), "{path}:{line}");
        }
    }
}

#[test]
fn functions_named_like_a_module_loader_of_another_language_count() {
    let source = include_str!("../../../../test/fixtures/oss/spike-vcompress_vm.h");
    let groups = find(&[("a.cpp", source), ("b.cpp", source)]);
    for line in [2, 3, 6] {
        assert!(groups[0].copies[0].line_numbers.contains(&line), "{line}");
    }
}

#[test]
fn documentation_comments_do_not_count() {
    let source = include_str!("../../../../test/fixtures/oss/arrayvec-array_string.rs");
    let groups = find(&[("a.rs", source), ("b.rs", source)]);
    let copies = groups.iter().flat_map(|group| &group.copies);
    let lines: Vec<u32> = copies.flat_map(|copy| copy.line_numbers.clone()).collect();
    assert!(lines.len() > 100);
    for line in [45, 53, 54, 55] {
        assert!(!lines.contains(&line), "{line}");
    }
}

#[test]
fn modules_that_forward_another_one_are_no_copies() {
    let forwarded = include_str!("../../../../test/fixtures/oss/visibilityjs-index.js");
    let named = include_str!("../../../../test/fixtures/oss/express-express.js");
    let chosen = include_str!("../../../../test/fixtures/oss/react-eslint-plugin-react-hooks.js");
    let read = |path: &str, source| {
        let source = CloneSource::read("javascript", source).unwrap();
        (path.to_owned(), source)
    };
    let sources = [
        read("forwarded/a.js", forwarded),
        read("forwarded/b.js", forwarded),
        read("named/a.js", named),
        read("named/b.js", named),
        read("chosen/a.js", chosen),
        read("chosen/b.js", chosen),
    ];
    let options = CloneOptions {
        min_tokens: 5,
        ..Default::default()
    };
    let groups = find_clones(&sources.into(), options).unwrap();
    let lines = |path: &str| -> Vec<u32> {
        (groups.iter().flat_map(|group| &group.copies))
            .filter(|copy| copy.path == path)
            .flat_map(|copy| copy.line_numbers.iter().copied())
            .collect()
    };
    assert!(lines("forwarded/a.js").is_empty());
    for (path, compared, dependencies) in [
        ("named/a.js", [77, 78], [18, 79]),
        ("chosen/a.js", [12, 14], [13, 15]),
    ] {
        let lines = lines(path);
        assert!(compared.iter().all(|line| lines.contains(line)), "{path}");
        assert!(
            !dependencies.iter().any(|line| lines.contains(line)),
            "{path}"
        );
    }
}

#[test]
fn different_constants_do_not_match() {
    let changed = TOTAL.replace("log.debug(sum)", "log.debug(true)");
    let other = TOTAL.replace("log.debug(sum)", "log.debug(false)");
    let groups = find(&[("a.ts", &changed), ("b.ts", &other)]);
    let copy = &groups[0].copies[0];
    // The line keeps its other tokens, so only their number tells.
    assert_eq!(
        copy.tokens,
        find(&[("a.ts", &changed), ("b.ts", &changed)])[0].copies[0].tokens - 1
    );
}

#[test]
fn deep_chains_do_not_overflow_the_stack() {
    let source = format!("const x = obj{};", ".a".repeat(30_000));
    let read = || CloneSource::read("javascript", &source).map(drop);
    let thread = std::thread::Builder::new().stack_size(1 << 20);
    std::thread::scope(|scope| thread.spawn_scoped(scope, read).unwrap().join().unwrap()).unwrap();
}

#[test]
fn a_long_copy_with_many_edits_is_one_pair() {
    let file = |edit: &str| -> String {
        (0..4000)
            .map(|index| {
                let signs: String = (0..14)
                    .map(|bit| format!(" {} q{bit}", if index >> bit & 1 == 1 { '+' } else { '-' }))
                    .collect();
                let edit = if index % 5 == 0 { "" } else { edit };
                format!("v = base(alpha, beta, gamma, delta){signs}{edit};\n")
            })
            .collect()
    };
    let sources = [("a.ts", file("")), ("b.ts", file(" * w"))].map(|(path, source)| {
        (
            path.to_owned(),
            CloneSource::read("typescript", &source).unwrap(),
        )
    });
    let files: Vec<_> = sources.iter().map(|(_, source)| source).collect();
    let pairs = super::pairs::find(&files, CloneOptions::default());
    let across: Vec<_> = pairs
        .iter()
        .filter(|pair| pair.runs[0].file != pair.runs[1].file)
        .collect();
    assert_eq!(across.len(), 1);
    for run in &across[0].runs {
        assert_eq!(run.units, 0..4000);
    }
}

#[test]
fn a_copy_does_not_leave_the_block_it_starts_in() {
    let source = include_str!("../../../../test/fixtures/oss/chaipcr-experiments_controller.rb");
    let groups = find(&[("a.rb", source)]);
    let copies = groups.iter().flat_map(|group| &group.copies);
    // The statements of a `begin` on line 1274, whose `rescue` is on line 1291.
    let copy = copies.clone().find(|copy| copy.start.line == 1279).unwrap();
    assert_eq!(copy.end.line, 1285);
}

#[test]
fn nested_groups_go_only_if_their_lines_stay() {
    let kubernetes = include_str!("../../../../test/fixtures/oss/kubernetes-generated.pb.go");
    let konva = include_str!("../../../../test/fixtures/oss/konva-Node.ts");
    for (path, source, lines) in [
        ("a.go", kubernetes, [11258, 11261, 22235, 23406].as_slice()),
        ("a.ts", konva, &[1589, 1602, 1609, 1622]),
    ] {
        let groups = find(&[(path, source)]);
        let copies: Vec<_> = groups.iter().flat_map(|group| &group.copies).collect();
        for line in lines {
            assert!(
                copies.iter().any(|copy| copy.line_numbers.contains(line)),
                "{path}:{line}"
            );
        }
    }
}

#[test]
fn exact_copies_have_equal_sizes() {
    let source = include_str!("../../../../test/fixtures/oss/zod-compile.ts");
    let source = CloneSource::read("typescript", source).unwrap();
    let options = CloneOptions {
        min_similarity: 100,
        ..CloneOptions::default()
    };
    let groups = find_clones(&BTreeMap::from([("a.ts".to_owned(), source)]), options).unwrap();
    let lines = |group: &CloneGroup| -> Vec<u32> {
        group.copies.iter().map(|copy| copy.start.line).collect()
    };
    assert!(groups.iter().any(|group| lines(group).contains(&1777)));
    for group in &groups {
        let tokens = group.copies[0].tokens;
        assert!(group.copies.iter().all(|copy| copy.tokens == tokens));
    }
}

#[test]
fn optional_punctuation_and_quote_styles_match_without_merging_distinct_constructs() {
    let exact = exact_pair_count;

    assert_eq!(
        exact(
            "a.ts",
            "export const build = (a: string, b: string,) => [\n  run('hello', \"it's\", `done`,),\n  { a, b, },\n];\n",
            "b.ts",
            "export const build = (a: string, b: string) => [\n  run(\"hello\", 'it\\'s', 'done'),\n  { a, b }\n]\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.py",
            "result = compute('alpha', 'beta',)\n",
            "b.py",
            "result = compute(\"alpha\", \"beta\");\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.rb",
            "result = compute('it\\'s', 'a\\\\nb')\n",
            "b.rb",
            "result = compute(\"it's\", \"a\\\\nb\");\n",
        ),
        1
    );

    assert_eq!(
        exact(
            "a.rb",
            "result = compute('a\\nb', value)\n",
            "b.rb",
            "result = compute(\"a\\nb\", value)\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.py",
            "result = wrap((item,), extra)\n",
            "b.py",
            "result = wrap((item), extra)\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.py",
            "result = compute(thing[index, other,], alpha)\n",
            "b.py",
            "result = compute(thing[index, other], alpha)\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.py",
            "result = compute(thing[index,], alpha, beta)\n",
            "b.py",
            "result = compute(thing[index], alpha, beta)\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.rs",
            "fn f(x: usize) -> usize { let value = { calculate(x) }; value }\n",
            "b.rs",
            "fn f(x: usize) -> usize { let value = { calculate(x); }; value }\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.rs",
            "fn f() { let out = quote!((#(#inner,)*)); select!(value,); }\n",
            "b.rs",
            "fn f() { let out = quote!((#(#inner)*)); select!(value,); }\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.rs",
            "fn f() { let out = compute(1, 2); select!(value,); }\n",
            "b.rs",
            "fn f() { let out = compute(1, 2); select!(value); }\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.ts",
            "function f(): [string] { const out: [string] = ['a']; return out; }\n",
            "b.ts",
            "function f(): [string,] { const out: [string,] = ['a']; return out; }\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.ts",
            "const x = init(ok); if (x) return 1; finish(x);\n",
            "b.ts",
            "const x = init(ok); if (x); return 1; finish(x);\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.ts",
            "const x = init(ok); while (x) step(); finish(x);\n",
            "b.ts",
            "const x = init(ok); while (x); step(); finish(x);\n",
        ),
        0
    );
    assert_eq!(
        CloneSource::read("typescript", "if (ok);\n")
            .unwrap()
            .tokens
            .len(),
        5
    );
    assert_eq!(
        CloneSource::read("typescript", "step();\n")
            .unwrap()
            .tokens
            .len(),
        3
    );
}

#[test]
fn plain_string_quote_styles_preserve_directives_escapes_and_interpolations() {
    let exact = exact_pair_count;
    assert_eq!(
        exact(
            "a.py",
            "result = compute('can\\'t\\nstop', other)\n",
            "b.py",
            "result = compute(\"can't\\nstop\", other)\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.js",
            "'use strict'; x = a + b;\n",
            "b.js",
            "\"use strict\"; x = a + b;\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.js",
            "'use strict'; x = a + b;\n",
            "b.js",
            "`use strict`; x = a + b;\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.js",
            "function f() { \"use strict\"; return 1; }\n",
            "b.js",
            "function f() { `use strict`; return 1; }\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.js",
            "#!/usr/bin/env node\n\"use strict\";\nx = a + b;\n",
            "b.js",
            "#!/usr/bin/env node\n`use strict`;\nx = a + b;\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.tsx",
            "export const View = () => <input placeholder=\"hello\" title={'a\\'b'} />;\n",
            "b.tsx",
            "export const View = () => <input placeholder='hello' title={\"a'b\"} />;\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.tsx",
            "export const View = () => <input placeholder=\"What\\'s new?\" />;\n",
            "b.tsx",
            "export const View = () => <input placeholder=\"What's new?\" />;\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.php",
            "<?php $out = str_replace(\"'\", \"\\'\", readline());\n",
            "b.php",
            "<?php $out = str_replace(\"'\", \"'\", readline());\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.js",
            "const out = String.raw`a\\'b`;\n",
            "b.js",
            "const out = String.raw`a'b`;\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.ts",
            "const out = `import('./${p}'), '${n}'`;\n",
            "b.ts",
            "const out = `import('./${p}\"), \"${n}'`;\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.py",
            "result = f\"\"\"{alpha}','{beta}\"\"\"\n",
            "b.py",
            "result = f\"\"\"{alpha}\",\"{beta}\"\"\"\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.js",
            "const slots = build([,], extra);\n",
            "b.js",
            "const slots = build([], extra);\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.js",
            "const count = check('123', extra);\n",
            "b.js",
            "const count = check(123, extra);\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.js",
            "for (step();;) { next(item); }\n",
            "b.js",
            "for (step();;) { next(item) }\n",
        ),
        1
    );
    assert_eq!(
        exact(
            "a.js",
            "for (step();;) { next(item); }\n",
            "b.js",
            "for (;step();) { next(item); }\n",
        ),
        0
    );
    assert_eq!(
        exact(
            "a.c",
            "int f(int x) { return check('a', x); }\n",
            "b.c",
            "int f(int x) { return check(\"a\", x); }\n",
        ),
        0
    );
}

fn exact_pair_count(path_a: &str, a: &str, path_b: &str, b: &str) -> usize {
    find_with(
        &[(path_a, a), (path_b, b)],
        CloneOptions {
            min_tokens: 6,
            min_similarity: 100,
            ..CloneOptions::default()
        },
    )
    .len()
}

#[test]
fn options_out_of_range_are_errors() {
    for (min_tokens, min_similarity) in [(0, 70), (50, 0), (50, 101)] {
        let options = CloneOptions {
            min_tokens,
            min_similarity,
            ..CloneOptions::default()
        };
        assert!(find_clones(&BTreeMap::new(), options).is_err());
    }
}
