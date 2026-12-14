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
    // 20 headers incur 2 baseline projections (131,072) + 10 symbolic evals (10,240) = 141,312
    // non-solver work (< 200,000), so exceeding 200,000 requires charging solver decisions.
    limited.budget.set(200_000);
    assert_eq!(limited.coverage().err().as_deref(), Some(WORK_LIMIT_ERROR));
}
