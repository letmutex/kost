//! Built-in AST rule forbidding trailing whitespace (Ktlint rule 41).

use super::lines::{exclusion_check, source_lines};
use crate::context::LintCtx;
use crate::rule::AstRule;
use crate::types::TextRange;

/// Rule that detects trailing whitespace at the end of lines.
pub struct NoTrailingSpaces;

impl AstRule for NoTrailingSpaces {
    fn id(&self) -> &'static str {
        "no-trailing-spaces"
    }

    fn interested_kinds(&self) -> &'static [&'static str] {
        &["source_file"]
    }

    fn needs_file_exclusions(&self) -> bool {
        true
    }

    fn check_node(&self, _node: tree_sitter::Node, _source: &[u8], _ctx: &mut LintCtx) {}

    fn has_after_node(&self) -> bool {
        true
    }

    fn after_node(&self, _node: tree_sitter::Node, source: &[u8], ctx: &mut LintCtx) {
        if !ctx.trim_trailing_whitespace() {
            return;
        }
        let ranges = std::mem::take(&mut ctx.multiline_string_ranges);
        scan_trailing_spaces(source, &ranges, ctx);
        ctx.multiline_string_ranges = ranges;
    }
}

fn scan_trailing_spaces(source: &[u8], excluded: &[(usize, usize)], ctx: &mut LintCtx) {
    let mut is_excluded = exclusion_check(excluded);
    for (number, offset, line) in source_lines(source) {
        let mut start = line.len();
        while start > 0 && matches!(line[start - 1], b' ' | b'\t') {
            start -= 1;
        }
        if start < line.len() && !is_excluded(offset + start) {
            ctx.report_range(
                TextRange::new(number, (start + 1) as u32, number, (line.len() + 1) as u32),
                "Trailing space(s)",
            );
        }
    }
}
