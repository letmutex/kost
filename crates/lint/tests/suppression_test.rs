use lint::Linter;

#[test]
fn suppress_annotation_inside_string_interpolation_is_respected() {
    let code = "val s = \"${run { @Suppress(\"ktlint:standard:no-semi\") val x = 1; x }}\"\n";
    let linter = Linter::standard();
    let report = linter.lint_source(code.as_bytes());
    assert!(
        !report
            .diagnostics()
            .iter()
            .any(|diag| diag.rule_id == "standard:no-semi"),
        "expected no-semi inside string interpolation to be suppressed, got: {:?}",
        report.diagnostics()
    );
}
