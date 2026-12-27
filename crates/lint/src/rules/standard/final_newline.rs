//! Built-in AST rule enforcing trailing newline at end of file (Ktlint rule 104).

use common::editorconfig::EndOfLine;

use crate::context::LintCtx;
use crate::rule::AstRule;
use crate::types::TextRange;

/// Rule that enforces that files end with a newline character.
pub struct FinalNewline;

impl AstRule for FinalNewline {
    fn id(&self) -> &'static str {
        "final-newline"
    }

    fn interested_kinds(&self) -> &'static [&'static str] {
        &["source_file"]
    }

    fn check_node(&self, _node: tree_sitter::Node, source: &[u8], ctx: &mut LintCtx) {
        if !ctx.insert_final_newline() || source.is_empty() || source.ends_with(b"\n") {
            return;
        }

        let uses_cr = ctx.editorconfig.and_then(|config| config.end_of_line) == Some(EndOfLine::Cr);
        if uses_cr && source.ends_with(b"\r") {
            return;
        }

        let mut line_number = 1;
        let mut last_line_start = 0;

        for (index, &byte) in source.iter().enumerate() {
            if byte == b'\n' || (uses_cr && byte == b'\r' && source.get(index + 1) != Some(&b'\n'))
            {
                line_number += 1;
                last_line_start = index + 1;
            }
        }

        let last_line = &source[last_line_start..];
        let char_count =
            std::str::from_utf8(last_line).map_or(last_line.len(), |line| line.chars().count());
        let last_col = (char_count + 1) as u32;

        ctx.report_range(
            TextRange::new(line_number, last_col, line_number, last_col),
            if uses_cr {
                "File must end with a newline (\\r)"
            } else {
                "File must end with a newline (\\n)"
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::Linter;
    use common::editorconfig::{EndOfLine, ResolvedEditorConfig};

    #[test]
    fn final_newline_accepts_configured_carriage_return() {
        let mut config = ResolvedEditorConfig::new();
        config.end_of_line = Some(EndOfLine::Cr);
        let report = Linter::standard().lint_str_with_config(
            "val value = 1\r",
            Some("Main.kt"),
            Some(&config),
        );
        assert!(
            !report
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.rule_id == "standard:final-newline")
        );
    }

    #[test]
    fn missing_final_newline_is_reported_after_last_carriage_return() {
        let mut config = ResolvedEditorConfig::new();
        config.end_of_line = Some(EndOfLine::Cr);
        let report = Linter::standard().lint_str_with_config(
            "// header\rval value = 1",
            Some("Main.kt"),
            Some(&config),
        );
        let diagnostic = report
            .diagnostics()
            .iter()
            .find(|diagnostic| diagnostic.rule_id == "standard:final-newline")
            .unwrap();
        assert_eq!(diagnostic.report_ranges[0].start_line, 2);
        assert_eq!(diagnostic.report_ranges[0].start_col, 14);
    }
}
