use tower_lsp::lsp_types::Position;
use tree_sitter::Node;

use super::ast_call::{find_call_pos, infer_view_arg_types};
use super::ast_eval::{AstEvalContext, infer_expression_node};
use super::call_parser::CallInfo;
use super::lambda_call::HigherOrderCallTarget;
use super::member::{MemberLookupMode, resolve_member_call_info_with_mode};
use super::types::KotlinType;
use crate::syntax::ast_call_view::AstCallView;

fn is_comment_kind(kind: &str) -> bool {
    matches!(kind, "comment" | "line_comment" | "multiline_comment")
}

/// Infer indexed access expression (e.g. `context["KEY"]`, `grid[row, col]`) via `operator fun get`
pub fn infer_indexing_node(ctx: &mut AstEvalContext, node: Node) -> Option<KotlinType> {
    let mut receiver_node = None;
    let mut suffix_node = None;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "indexing_suffix" {
            suffix_node = Some(child);
            break;
        }
        if child.is_named() && !is_comment_kind(child.kind()) && receiver_node.is_none() {
            receiver_node = Some(child);
        }
    }
    let receiver = receiver_node?;
    let suffix = suffix_node?;

    let mut index_nodes = Vec::new();
    let mut suffix_cursor = suffix.walk();
    for child in suffix.children(&mut suffix_cursor) {
        if child.is_named() && !is_comment_kind(child.kind()) {
            index_nodes.push(child);
        }
    }
    if index_nodes.is_empty() {
        return None;
    }

    let receiver_ty = infer_expression_node(&mut ctx.sub().with_expected(None), receiver)?;
    let mut value_args = Vec::with_capacity(index_nodes.len());
    let mut inferred_args = Vec::with_capacity(index_nodes.len());
    for arg_node in index_nodes {
        let arg_text = ctx.node_text(arg_node)?;
        value_args.push(arg_text);
        inferred_args.push(infer_expression_node(
            &mut ctx.sub().with_expected(None),
            arg_node,
        ));
    }

    let member_call = common::concat_str!("get(", value_args.join(", "), ")");
    let call_info = CallInfo {
        callee: "get",
        explicit_type_args: Vec::new(),
        value_args,
    };
    let index_pos = if ctx.node_source == ctx.source {
        crate::position::point_to_position(suffix.start_position())
    } else {
        ctx.pos
    };

    resolve_member_call_info_with_mode(
        ctx.sub_with_pos(index_pos),
        &receiver_ty,
        &member_call,
        &call_info,
        &inferred_args,
        MemberLookupMode::CallableOnly,
        receiver_ty.is_nullable(),
    )
}

pub(crate) fn extract_call_lambda<'a>(view: &AstCallView<'a>) -> Option<(Node<'a>, usize)> {
    if let Some(trailing) = view.trailing_lambda {
        let lambda = AstCallView::unwrap_lambda(trailing).unwrap_or(trailing);
        return Some((lambda, view.value_arguments.len()));
    }
    for (idx, arg) in view.value_arguments.iter().enumerate() {
        if let Some(arg_expr) = AstCallView::argument_expression(*arg)
            && let Some(lambda) = AstCallView::unwrap_lambda(arg_expr)
        {
            return Some((lambda, idx));
        }
    }
    None
}

fn try_infer_higher_order_invoke(
    ctx: &mut AstEvalContext,
    call_node: Node,
    callee_ty: &KotlinType,
    view: &AstCallView,
    call_pos: Position,
) -> Option<KotlinType> {
    let (lambda_node, arg_idx) = extract_call_lambda(view)?;
    let call_root = if ctx.node_source == ctx.source {
        ctx.root.unwrap_or(call_node)
    } else {
        call_node
    };
    let target = HigherOrderCallTarget {
        call_node,
        lambda_node,
        arg_idx,
        callee: "invoke",
        call_source: ctx.node_source,
        call_root,
        extensions_only: callee_ty.is_nullable(),
    };
    super::lambda_call::resolve_higher_order_call_node(
        ctx.sub_with_pos(call_pos),
        Some(callee_ty),
        &target,
    )
}

/// Infer an `invoke` operator call on an expression whose evaluated type is `callee_ty`
pub fn infer_invoke_on_type(
    ctx: &mut AstEvalContext,
    call_node: Node,
    callee_ty: &KotlinType,
    call_view: Option<&AstCallView>,
    call_pos: Position,
) -> Option<KotlinType> {
    if let KotlinType::Function { return_type, .. } = callee_ty {
        return Some((**return_type).clone());
    }

    if let Some(view) = call_view
        && let Some(res) = try_infer_higher_order_invoke(ctx, call_node, callee_ty, view, call_pos)
    {
        return Some(res);
    }

    let explicit_type_args: Vec<String> = call_view
        .map(|view| {
            view.type_arguments
                .iter()
                .filter_map(|arg| ctx.node_text(*arg).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut value_args: Vec<&str> = call_view
        .map(|view| {
            view.value_arguments
                .iter()
                .filter_map(|arg| ctx.node_text(*arg))
                .collect()
        })
        .unwrap_or_default();
    let mut inferred_args = call_view
        .map(|view| infer_view_arg_types(ctx, view))
        .unwrap_or_default();
    if let Some(view) = call_view
        && let Some(trailing) = view.trailing_lambda
    {
        let lambda = AstCallView::unwrap_lambda(trailing).unwrap_or(trailing);
        if let Some(text) = ctx.node_text(lambda) {
            value_args.push(text);
            inferred_args.push(infer_expression_node(
                &mut ctx.sub().with_expected(None),
                lambda,
            ));
        }
    }

    let member_call = common::concat_str!("invoke(", value_args.join(", "), ")");
    let call_info = CallInfo {
        callee: "invoke",
        explicit_type_args,
        value_args,
    };

    resolve_member_call_info_with_mode(
        ctx.sub_with_pos(call_pos),
        callee_ty,
        &member_call,
        &call_info,
        &inferred_args,
        MemberLookupMode::CallableOnly,
        callee_ty.is_nullable(),
    )
}

/// Evaluate `callee_node` as a value expression and resolve `operator fun invoke` on its type
pub fn infer_invoke_on_callee(
    ctx: &mut AstEvalContext,
    call_node: Node,
    callee_node: Node,
    call_view: Option<&AstCallView>,
) -> Option<KotlinType> {
    let callee_ty = infer_expression_node(&mut ctx.sub().with_expected(None), callee_node)?;
    let call_pos = find_call_pos(call_view, call_node);
    infer_invoke_on_type(ctx, call_node, &callee_ty, call_view, call_pos)
}

fn has_local_value_binding(ctx: &AstEvalContext, name: &str, lookup_pos: Position) -> bool {
    let Some(root) = ctx.root else {
        return false;
    };
    let offset = crate::position::position_to_byte_offset(lookup_pos, ctx.source);
    let Some(target_node) = root
        .named_descendant_for_byte_range(offset, offset)
        .or_else(|| crate::parser::find_node_at_position(root, lookup_pos))
    else {
        return false;
    };
    let Some(binding) = crate::syntax::scope::find_lexical_binding_node_before(
        target_node,
        name,
        ctx.source,
        offset,
        crate::syntax::scope::BindingRole::Value,
    ) else {
        return false;
    };
    let owner = if binding.kind() == "variable_declaration"
        && binding
            .parent()
            .is_some_and(|p| p.kind() == "property_declaration")
    {
        binding.parent().unwrap()
    } else {
        binding
    };
    !owner
        .parent()
        .is_some_and(|p| matches!(p.kind(), "source_file" | "class_body"))
}

/// Resolve `operator fun invoke` if `callee_node` refers to a local binding or local variable
pub fn infer_local_invoke(
    ctx: &mut AstEvalContext,
    call_node: Node,
    callee_node: Node,
    call_view: Option<&AstCallView>,
) -> Option<KotlinType> {
    let name = ctx.node_text(callee_node)?;
    let lookup_pos = if ctx.node_source == ctx.source {
        crate::position::point_to_position(callee_node.start_position())
    } else {
        ctx.pos
    };
    let local_ty = ctx
        .local_bindings
        .iter()
        .rev()
        .find(|(k, _)| k == name)
        .map(|(_, ty)| ty.clone())
        .or_else(|| {
            has_local_value_binding(ctx, name, lookup_pos).then(|| {
                super::variable::resolve_local_receiver_traced(
                    ctx.index,
                    ctx.current_url,
                    name,
                    lookup_pos,
                    ctx.source,
                    ctx.root,
                    ctx.depth + 1,
                    ctx.tracer,
                )
            })?
        })?;
    let call_pos = find_call_pos(call_view, call_node);
    infer_invoke_on_type(ctx, call_node, &local_ty, call_view, call_pos)
}
