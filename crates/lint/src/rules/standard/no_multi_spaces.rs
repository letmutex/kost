//! Built-in AST rule forbidding unnecessary consecutive spaces (Ktlint rule 40).

use super::lines::{exclusion_check, source_lines};
use crate::context::LintCtx;
use crate::rule::AstRule;
use crate::types::TextRange;

/// Rule that detects multiple consecutive spaces outside of indentation and comments/strings.
pub struct NoMultiSpaces;

impl AstRule for NoMultiSpaces {
    fn id(&self) -> &'static str {
        "no-multi-spaces"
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
        let ranges = std::mem::take(&mut ctx.all_string_and_comment_ranges);
        scan_multi_spaces(source, &ranges, ctx);
        ctx.all_string_and_comment_ranges = ranges;
    }
}

fn scan_multi_spaces(source: &[u8], excluded: &[(usize, usize)], ctx: &mut LintCtx) {
    let mut is_excluded = exclusion_check(excluded);
    for (number, offset, line) in source_lines(source) {
        let Some(mut index) = line.iter().position(|byte| !matches!(byte, b' ' | b'\t')) else {
            continue;
        };
        while index < line.len() {
            if line[index] != b' ' {
                index += 1;
                continue;
            }
            let start = index;
            while index < line.len() && line[index] == b' ' {
                index += 1;
            }
            if index - start > 1 && !is_excluded(offset + start) {
                ctx.report_range(
                    TextRange::new(number, (start + 1) as u32, number, (index + 1) as u32),
                    "Unnecessary space(s)",
                );
            }
        }
    }
}
