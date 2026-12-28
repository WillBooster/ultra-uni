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
    let sources: BTreeMap<_, _> = files
        .iter()
        .map(|&(path, source)| {
            let language = crate::detect_language(path).unwrap();
            let read = CloneSource::read(&language, source).unwrap();
            (path.to_owned(), read)
        })
        .collect();
    find_clones(&sources, CloneOptions::default()).unwrap()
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
    for copy in groups.iter().flat_map(|group| &group.copies) {
        let lines = copy.start.line..=copy.end.line;
        assert!(copy.line_numbers.iter().all(|line| lines.contains(line)));
    }
}

#[test]
fn options_out_of_range_are_errors() {
    for (min_tokens, min_similarity) in [(0, 70), (50, 0), (50, 101)] {
        let options = CloneOptions {
            min_tokens,
            min_similarity,
        };
        assert!(find_clones(&BTreeMap::new(), options).is_err());
    }
}
