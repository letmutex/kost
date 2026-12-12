use tree_sitter::Node;

use super::ast_eval::AstEvalContext;
use super::types::KotlinType;

/// Infer type for terminal literal AST nodes according to tree-sitter-kotlin grammar
pub fn infer_literal(ctx: &AstEvalContext, node: Node) -> Option<KotlinType> {
    let text = ctx.node_text(node)?;
    infer_literal_kind_and_text(node.kind(), text)
}

/// Infer literal type by node kind and source text
pub fn infer_literal_kind_and_text(kind: &str, text: &str) -> Option<KotlinType> {
    match kind {
        "integer_literal" | "long_literal" | "hex_literal" | "bin_literal" | "unsigned_literal" => {
            integer_type(text, false)
        }
        "real_literal" | "float_literal" => {
            if text.ends_with('F') || text.ends_with('f') {
                Some(KotlinType::FLOAT)
            } else {
                Some(KotlinType::DOUBLE)
            }
        }
        "boolean_literal" => Some(KotlinType::BOOLEAN),
        "character_literal" => Some(KotlinType::CHAR),
        "string_literal" | "line_string_expression" | "multi_line_string_expression" => {
            Some(KotlinType::STRING)
        }
        "null" | "null_literal" => Some(KotlinType::NOTHING.make_nullable()),
        _ => None,
    }
}

pub(super) fn infer_negative_literal(ctx: &AstEvalContext, node: Node) -> Option<KotlinType> {
    if node.child(0)?.kind() != "-" {
        return None;
    }
    let operand = node.named_child(0)?;
    match operand.kind() {
        "integer_literal" | "long_literal" | "hex_literal" | "bin_literal" => {
            integer_type(ctx.node_text(operand)?, true)
        }
        "real_literal" | "float_literal" => infer_literal(ctx, operand),
        _ => None,
    }
}

fn integer_type(token: &str, negative: bool) -> Option<KotlinType> {
    let digits = token.trim_end_matches(['L', 'l']);
    let long = digits.len() != token.len();
    let magnitude = digits.trim_end_matches(['U', 'u']);
    let unsigned = magnitude.len() != digits.len();
    let (radix, body) = match magnitude.as_bytes() {
        [b'0', b'x' | b'X', ..] => (16, &magnitude[2..]),
        [b'0', b'b' | b'B', ..] => (2, &magnitude[2..]),
        _ => (10, magnitude),
    };
    let value = body
        .chars()
        .filter(|digit| *digit != '_')
        .try_fold(0u64, |value, digit| {
            value
                .checked_mul(radix as u64)?
                .checked_add(digit.to_digit(radix)? as u64)
        })?;
    if unsigned {
        Some(if long || value > u32::MAX as u64 {
            KotlinType::ULONG
        } else {
            KotlinType::UINT
        })
    } else if value > i64::MAX as u64 + u64::from(negative) {
        None
    } else if long || value > i32::MAX as u64 + u64::from(negative) {
        Some(KotlinType::LONG)
    } else {
        Some(KotlinType::INT)
    }
}

/// Check if an AST node kind is a terminal literal
pub fn is_literal_kind(kind: &str) -> bool {
    matches!(
        kind,
        "integer_literal"
            | "long_literal"
            | "hex_literal"
            | "bin_literal"
            | "unsigned_literal"
            | "real_literal"
            | "float_literal"
            | "boolean_literal"
            | "character_literal"
            | "string_literal"
            | "line_string_expression"
            | "multi_line_string_expression"
            | "null"
            | "null_literal"
    )
}
