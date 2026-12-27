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
    let function = details.halstead.as_ref().unwrap();
    assert!(function.effort > 0.0);
    assert!(metrics.halstead.unwrap().length >= function.length);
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
