//! Built-in AST rule forbidding consecutive blank lines (Ktlint rule 70).

use super::lines::{exclusion_check, source_lines};
use crate::context::LintCtx;
use crate::rule::AstRule;
use crate::types::TextRange;

/// Rule that limits consecutive blank lines throughout the file to at most one.
pub struct NoConsecutiveBlankLines;

impl AstRule for NoConsecutiveBlankLines {
    fn id(&self) -> &'static str {
        "no-consecutive-blank-lines"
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
        let ranges = std::mem::take(&mut ctx.multiline_string_and_comment_ranges);
        scan_consecutive_blank_lines(source, &ranges, ctx);
        ctx.multiline_string_and_comment_ranges = ranges;
    }
}

fn scan_consecutive_blank_lines(source: &[u8], excluded: &[(usize, usize)], ctx: &mut LintCtx) {
    let mut is_excluded = exclusion_check(excluded);
    let mut previous_blank = false;
    for (number, offset, line) in source_lines(source) {
        let blank = line.iter().all(|byte| matches!(byte, b' ' | b'\t')) && !is_excluded(offset);
        if blank && previous_blank {
            ctx.report_range(
                TextRange::new(number, 1, number, 1),
                "Needless blank line(s)",
            );
        }
        previous_blank = blank;
    }
}
