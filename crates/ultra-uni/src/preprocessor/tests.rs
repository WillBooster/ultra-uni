use super::*;

#[test]
fn coverage_charges_solver_decisions_against_work_budget() {
    let mut source = String::new();
    for i in 0..10 {
        source.push_str(&format!(
            "#if (X == 0) && (X == {})\nint x{i};\n#endif\n",
            i + 1
        ));
    }
    let (_, written) = crate::parse("c", &source).unwrap();
    let directives = crate::directives("c", &source, written.as_ref(), Recovery::Repair)
        .unwrap()
        .unwrap();
    assert!(directives.coverage().is_ok());

    let limited = crate::directives("c", &source, written.as_ref(), Recovery::Repair)
        .unwrap()
        .unwrap();
    // 20 headers incur 1 base projection (65,536) + 10 symbolic evals (10,240) = 75,776
    // non-solver work (< 200,000), so exceeding 200,000 requires charging solver decisions.
    limited.budget.set(200_000);
    assert_eq!(limited.coverage().err().as_deref(), Some(WORK_LIMIT_ERROR));
}

/// The diagnostics of a file with eight configurations that all lack the same bracket, and what is
/// left of `budget`.
fn diagnose_eight_configurations(budget: usize) -> (String, Vec<crate::lint::Diagnostic>, usize) {
    let mut source = "int first(void) {\n  if (1) {\n    return 1;\n  return 0;\n}\n".to_owned();
    for i in 0..8 {
        let keyword = if i == 0 { "if" } else { "elif" };
        source.push_str(&format!("#{keyword} X == {i}\nint x{i};\n"));
    }
    source.push_str("#endif\n");
    let (_, written) = crate::parse("c", &source).unwrap();
    let directives = crate::directives("c", &source, written.as_ref(), Recovery::Repair)
        .unwrap()
        .unwrap();
    assert!(directives.coverage().unwrap().selections.len() >= 8);
    let mut brackets = crate::brackets::Search::default();
    brackets.budget = budget;
    let options = crate::lint::Options::default();
    let diagnostics = directives
        .diagnose(usize::MAX, &options, &mut brackets)
        .unwrap();
    (source, diagnostics, brackets.budget)
}

#[test]
fn configurations_share_the_search_for_a_missing_bracket() {
    let (source, diagnostics, left) = diagnose_eight_configurations(1 << 20);
    let messages: Vec<_> = diagnostics.iter().map(|it| it.message.as_str()).collect();
    assert_eq!(messages, ["Missing } to close the { on line 2"]);
    let parses = ((1 << 20) - left) / source.len();
    assert!((1..8).contains(&parses), "{parses} more parses");
}

#[test]
fn reports_errors_without_a_budget_to_locate_brackets() {
    let (_, diagnostics, _) = diagnose_eight_configurations(0);
    assert!(!diagnostics.is_empty());
    assert!(diagnostics.iter().all(|it| it.message == "Missing }"));
}
