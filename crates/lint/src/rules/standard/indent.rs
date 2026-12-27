//! Built-in AST rule enforcing indentation conventions (Ktlint rule 102).

use super::lines::{exclusion_check, source_lines};
use crate::context::LintCtx;
use crate::rule::AstRule;
use crate::types::TextRange;

/// Rule enforcing uniform 4-space indentation.
pub struct Indent;

impl AstRule for Indent {
    fn id(&self) -> &'static str {
        "indent"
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
        if source.is_empty() {
            return;
        }

        if source.starts_with(b" ") || source.starts_with(b"\t") {
            let mut length = 0;
            while length < source.len() && (source[length] == b' ' || source[length] == b'\t') {
                length += 1;
            }
            if length < source.len() && source[length] != b'\n' && source[length] != b'\r' {
                ctx.report_range(
                    TextRange::new(1, 1, 1, (length + 1) as u32),
                    "Unexpected indentation",
                );
            }
        }

        let ranges = std::mem::take(&mut ctx.multiline_string_ranges);
        scan_line_indentation(source, &ranges, ctx);
        ctx.multiline_string_ranges = ranges;
    }
}

fn scan_line_indentation(source: &[u8], excluded: &[(usize, usize)], ctx: &mut LintCtx) {
    if ctx.indent_style() == common::editorconfig::IndentStyle::Tab || !source.contains(&b'\t') {
        return;
    }
    let mut is_excluded = exclusion_check(excluded);
    for (number, offset, line) in source_lines(source) {
        let Some(indent) = line.iter().position(|byte| !matches!(byte, b' ' | b'\t')) else {
            continue;
        };
        if line[..indent].contains(&b'\t') && !is_excluded(offset) {
            ctx.report_range(
                TextRange::new(number, 1, number, (indent + 1) as u32),
                "Unexpected tab character(s)",
            );
        }
    }
}
