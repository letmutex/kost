//! Built-in AST rule enforcing maximum line length (Ktlint rule 103).

use super::lines::{exclusion_check, source_lines};
use crate::context::LintCtx;
use crate::rule::AstRule;
use crate::types::TextRange;

const DEFAULT_MAX_LINE_LENGTH: usize = 140;

/// Rule that detects lines exceeding the configured maximum character limit.
pub struct MaxLineLength;

impl AstRule for MaxLineLength {
    fn id(&self) -> &'static str {
        "max-line-length"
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
        let max_len = match ctx.max_line_length() {
            Some(common::editorconfig::LineLengthSetting::Off) => return,
            Some(common::editorconfig::LineLengthSetting::Value(len)) => len,
            None => DEFAULT_MAX_LINE_LENGTH,
        };
        let ranges = std::mem::take(&mut ctx.max_line_length_exclusions);
        scan_line_lengths(source, &ranges, max_len, ctx);
        ctx.max_line_length_exclusions = ranges;
    }
}

fn scan_line_lengths(
    source: &[u8],
    excluded: &[(usize, usize)],
    max_len: usize,
    ctx: &mut LintCtx,
) {
    let mut is_excluded = exclusion_check(excluded);
    for (number, offset, line) in source_lines(source) {
        // UTF-8 cannot have more characters than bytes.
        if line.len() <= max_len || is_excluded(offset) || is_exempt_line(trim_ascii_start(line)) {
            continue;
        }
        let length = std::str::from_utf8(line).map_or(line.len(), |text| text.chars().count());
        if length > max_len {
            let message =
                common::concat_str!("Exceeded max line length (", &max_len.to_string(), ")");
            ctx.report_range(
                TextRange::new(number, (max_len + 1) as u32, number, (length + 1) as u32),
                message,
            );
        }
    }
}

fn trim_ascii_start(bytes: &[u8]) -> &[u8] {
    let mut start = 0;
    while start < bytes.len() && (bytes[start] == b' ' || bytes[start] == b'\t') {
        start += 1;
    }
    &bytes[start..]
}

fn is_exempt_line(trimmed: &[u8]) -> bool {
    trimmed.starts_with(b"package ")
        || trimmed.starts_with(b"import ")
        || trimmed.starts_with(b"//")
        || (trimmed.starts_with(b"/*") && trimmed.ends_with(b"*/"))
}
