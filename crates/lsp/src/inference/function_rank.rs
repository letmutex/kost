use std::collections::HashSet;
use tower_lsp::lsp_types::{SymbolKind, Url};

use super::call_parser::CallInfo;
use super::context::InferenceContext;
use super::overload::{TypedCandidate, score_typed_candidate};
use super::qualification::{is_container_member_imported, is_declaration_visible, qualify_type};
use super::scope_function::collect_visible_containers_url_depth;
use super::scope_stack::{eval_function_expr_with_scope, extract_function_expr_body};
use super::types::KotlinType;
use crate::indexer::{DeclarationItem, WorkspaceIndex};
use crate::parser::{extract_type_annotation, find_node_at_position, parse_source};
use crate::syntax::ast_call_view::{ParsedCallArg, parse_call_arg};
use crate::syntax::signature::extract_receiver_type_from_signature;

pub(crate) fn is_callable_top_level_or_in_scope(
    ctx: &InferenceContext<'_, '_, '_>,
    url: &Url,
    decl: &DeclarationItem,
    visible_containers: &mut Option<HashSet<String>>,
) -> bool {
    if !matches!(decl.kind, SymbolKind::FUNCTION | SymbolKind::METHOD) {
        return false;
    }
    if decl.is_private && url != ctx.current_url {
        return false;
    }
    let Some(ref container) = decl.container_name else {
        return is_declaration_visible(ctx.index, ctx.current_url, url, decl);
    };
    let short_container = container.rsplit('.').next().unwrap_or(container.as_str());
    if is_container_member_imported(ctx.index, ctx.current_url, short_container, &decl.name) {
        return true;
    }
    let containers = visible_containers.get_or_insert_with(|| {
        collect_visible_containers_url_depth(
            ctx.index,
            ctx.current_url,
            ctx.root,
            ctx.pos,
            ctx.source,
            ctx.depth,
        )
    });
    if !containers.contains(container.as_str()) && !containers.contains(short_container) {
        return false;
    }
    let is_extension = decl
        .signature
        .as_deref()
        .and_then(extract_receiver_type_from_signature)
        .is_some();
    !is_extension || is_declaration_visible(ctx.index, ctx.current_url, url, decl)
}

pub(crate) fn rank_top_level_candidates<'a>(
    candidates: &[(
        &'a std::sync::Arc<Url>,
        &'a std::sync::Arc<DeclarationItem>,
        TypedCandidate<'a>,
    )],
    parsed_args: &[ParsedCallArg],
    inferred_arg_types: &[Option<KotlinType>],
    index: &WorkspaceIndex,
    strict_arity: bool,
) -> Vec<usize> {
    let mut scored: Vec<_> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, (url, decl, typed))| {
            let is_src = crate::indexer::is_source_url(url);
            let score =
                score_typed_candidate(typed, is_src, parsed_args, inferred_arg_types, index)?;
            if strict_arity && !score.all_required_satisfied {
                return None;
            }
            let is_top_level = decl.container_name.is_none() && typed.sig_info.receiver.is_none();
            Some((idx, (score, is_top_level)))
        })
        .collect();
    scored.sort_by_key(|a| std::cmp::Reverse(a.1));
    if scored.is_empty() {
        if strict_arity {
            Vec::new()
        } else {
            (0..candidates.len()).collect()
        }
    } else {
        scored.into_iter().map(|(idx, _)| idx).collect()
    }
}

pub(crate) fn matches_strict_arity(
    decl: &DeclarationItem,
    url: &Url,
    call_info: &CallInfo,
    index: &WorkspaceIndex,
) -> bool {
    let parsed_args: Vec<_> = call_info
        .value_args
        .iter()
        .map(|arg| parse_call_arg(arg))
        .collect();
    let typed = TypedCandidate::new(decl);
    let is_src = crate::indexer::is_source_url(url);
    score_typed_candidate(&typed, is_src, &parsed_args, &[], index)
        .is_some_and(|score| score.all_required_satisfied)
}

pub(crate) fn find_local_function_return_type_with_scope(
    ctx: InferenceContext<'_, '_, '_>,
    fn_name: &str,
    local_only: bool,
) -> Option<KotlinType> {
    let parsed_tree = ctx
        .root
        .is_none()
        .then(|| parse_source(ctx.source))
        .flatten();
    let root_node = ctx
        .root
        .or_else(|| parsed_tree.as_ref().map(|t| t.root_node()))?;
    let target_node = find_node_at_position(root_node, ctx.pos)?;
    let offset = crate::position::position_to_byte_offset(ctx.pos, ctx.source);
    let found_node = crate::syntax::scope::find_lexical_binding_node_before(
        target_node,
        fn_name,
        ctx.source,
        offset,
        crate::syntax::scope::BindingRole::DirectCall,
    )?;
    if found_node.kind() != "function_declaration" {
        return None;
    }
    if local_only
        && found_node
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), "source_file" | "class_body"))
    {
        return None;
    }
    if let Some(ret_str) = extract_type_annotation(&found_node, ctx.source)
        && let Some(ret_ty) = KotlinType::parse(ret_str)
    {
        return Some(qualify_type(ctx.index, ctx.current_url, &ret_ty));
    }
    let Some(expr_node) = extract_function_expr_body(&found_node) else {
        return Some(KotlinType::UNIT);
    };
    eval_function_expr_with_scope(
        ctx.index,
        ctx.current_url,
        ctx.source,
        root_node,
        expr_node,
        ctx.depth,
    )
}
