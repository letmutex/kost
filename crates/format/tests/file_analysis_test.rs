use format::{FormattingOptions, format_default};

#[test]
fn format_preserves_kdoc_imports_and_removes_unused_imports_and_redundant_semicolons() {
    let source = concat!(
        "package demo;\n\n",
        "import a.UnusedImport;\n",
        "import a.UsedInCode;\n",
        "import a.UsedInKdoc;\n\n",
        "/** See [UsedInKdoc] */\n",
        "enum class Status {\n",
        "    OK;\n",
        "}\n\n",
        "fun f() {\n",
        "    val x = UsedInCode();\n",
        "}\n",
    );

    let formatted = format_default(source).expect("formatting should succeed");
    assert!(formatted.contains("import a.UsedInCode"));
    assert!(formatted.contains("import a.UsedInKdoc"));
    assert!(!formatted.contains("UnusedImport"));
    assert!(!formatted.contains(';'));
}

#[test]
fn format_preserves_unused_imports_and_removes_redundant_semicolons_when_pruning_disabled() {
    let source = concat!(
        "import a.UnusedImport\n\n",
        "enum class Status {\n",
        "    OK;\n",
        "}\n",
    );
    let mut options = FormattingOptions::default();
    options.remove_unused_imports = false;

    let formatted = format::format(source, &options).expect("formatting should succeed");
    assert!(formatted.contains("import a.UnusedImport"));
    assert!(!formatted.contains(';'));
}
