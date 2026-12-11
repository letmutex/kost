use std::collections::HashSet;
use tower_lsp::lsp_types::{Position, SymbolKind, Url};
use tree_sitter::Node;

use super::call::solve_call_decl_info_return_type_traced;
use super::call_parser::{CallInfo, parse_call_expression};
use super::constructor::find_constructor_return_type;
use super::context::InferenceContext;
use super::function_rank::{
    find_local_function_return_type_with_scope, is_callable_top_level_or_in_scope,
    matches_strict_arity, rank_top_level_candidates,
};
use super::overload::TypedCandidate;
use super::qualification::{is_aliased_import_target, qualify_type};
pub use super::scope_stack::infer_single_expression_function_return_type;
use super::scope_stack::infer_single_expression_with_root;
use super::signature::SignatureInfo;
use super::trace::Tracer;
use super::types::KotlinType;
use crate::indexer::{DeclarationItem, WorkspaceIndex};
use crate::syntax::ast_call_view::parse_call_arg;
use crate::syntax::signature::extract_return_type_from_signature;

/// Infer the return type of a function given its name and calling context
pub fn infer_function_return_type(
    index: &WorkspaceIndex,
    current_url: &Url,
    fn_name: &str,
    pos: Position,
    source: &str,
    root: Option<Node>,
) -> Option<KotlinType> {
    find_function_return_type_depth(index, current_url, fn_name, pos, source, root, 0)
}

/// Find function return type from uppercase constructor heuristic, declaration index, or definition lookup
pub fn find_function_return_type(
    index: &WorkspaceIndex,
    current_url: &Url,
    fn_name: &str,
    pos: Position,
    source: &str,
    root: Option<Node>,
) -> Option<KotlinType> {
    find_function_return_type_depth(index, current_url, fn_name, pos, source, root, 0)
}

/// Find function return type with recursion depth guard
pub fn find_function_return_type_depth(
    index: &WorkspaceIndex,
    current_url: &Url,
    call_expr: &str,
    pos: Position,
    source: &str,
    root: Option<Node>,
    depth: usize,
) -> Option<KotlinType> {
    find_function_return_type_with_arity(
        index,
        current_url,
        call_expr,
        pos,
        source,
        root,
        depth,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn find_function_return_type_with_arity(
    index: &WorkspaceIndex,
    current_url: &Url,
    call_expr: &str,
    pos: Position,
    source: &str,
    root: Option<Node>,
    depth: usize,
    strict_arity: bool,
) -> Option<KotlinType> {
    if depth > super::MAX_INFERENCE_DEPTH {
        return None;
    }
    let call_info = parse_call_expression(call_expr);
    let fn_name = call_info.callee;

    let mut tracer = Tracer::Noop;
    let mut ctx = InferenceContext::new(index, current_url, pos, source, root, depth, &mut tracer);

    if let Some(ctor_type) = find_constructor_return_type(ctx.reborrow(), fn_name, &call_info) {
        return Some(ctor_type);
    }

    if let Some(inferred) =
        find_top_level_function_return_type(ctx.reborrow(), fn_name, &call_info, strict_arity)
    {
        return Some(inferred);
    }

    if let Some(inferred) =
        find_definition_function_return_type(ctx.reborrow(), fn_name, &call_info, strict_arity)
    {
        return Some(inferred);
    }

    find_local_function_return_type_with_scope(ctx, fn_name, strict_arity)
}

fn find_top_level_function_return_type(
    mut ctx: InferenceContext<'_, '_, '_>,
    fn_name: &str,
    call_info: &CallInfo,
    strict_arity: bool,
) -> Option<KotlinType> {
    let decls = ctx.index.name_to_decls.get(fn_name)?;
    let mut visible_containers: Option<HashSet<String>> = None;
    let candidates: Vec<_> = decls
        .iter()
        .filter(|(url, decl)| {
            is_callable_top_level_or_in_scope(&ctx, url.as_ref(), decl, &mut visible_containers)
        })
        .map(|(url, decl)| (url, decl, TypedCandidate::new(decl.as_ref())))
        .collect();
    if candidates.is_empty() {
        return None;
    }

    let parsed_args: Vec<_> = call_info
        .value_args
        .iter()
        .map(|arg| parse_call_arg(arg))
        .collect();
    let inferred_arg_types = super::member_ranking::infer_call_argument_types(
        ctx.index,
        ctx.current_url,
        call_info,
        ctx.pos,
        ctx.source,
        ctx.root,
        ctx.depth,
    );

    for idx in rank_top_level_candidates(
        &candidates,
        &parsed_args,
        &inferred_arg_types,
        ctx.index,
        strict_arity,
    ) {
        let (url, decl, ref typed) = candidates[idx];
        if let Some(inferred) = resolve_candidate_decl_return_type(
            ctx.sub(),
            url.as_ref(),
            decl.as_ref(),
            Some(&typed.sig_info),
            call_info,
            Some(&inferred_arg_types),
        ) {
            return Some(inferred);
        }
    }
    None
}

fn find_definition_function_return_type(
    mut ctx: InferenceContext<'_, '_, '_>,
    fn_name: &str,
    call_info: &CallInfo,
    strict_arity: bool,
) -> Option<KotlinType> {
    let cf = ctx.index.files.get(ctx.current_url)?;
    let mut visible_containers: Option<HashSet<String>> = None;
    if let Some(decl) = cf.declarations.iter().find(|d| {
        d.name == fn_name
            && is_callable_top_level_or_in_scope(&ctx, ctx.current_url, d, &mut visible_containers)
            && (!strict_arity || matches_strict_arity(d, ctx.current_url, call_info, ctx.index))
    }) {
        let current_url = ctx.current_url.clone();
        return resolve_candidate_decl_return_type(ctx, &current_url, decl, None, call_info, None);
    }
    let imp = cf
        .imports
        .iter()
        .find(|i| i.alias.as_deref() == Some(fn_name))?;
    let real_name = imp.path.rsplit('.').next().unwrap_or(fn_name);
    for (url, decl) in ctx.index.name_to_decls.get(real_name)? {
        if matches!(decl.kind, SymbolKind::FUNCTION | SymbolKind::METHOD)
            && is_aliased_import_target(ctx.index, imp, url.as_ref(), decl)
            && (!strict_arity || matches_strict_arity(decl, url.as_ref(), call_info, ctx.index))
            && let Some(inferred) = resolve_candidate_decl_return_type(
                ctx.sub(),
                url.as_ref(),
                decl.as_ref(),
                None,
                call_info,
                None,
            )
        {
            return Some(inferred);
        }
    }
    None
}

fn resolve_candidate_decl_return_type(
    ctx: InferenceContext<'_, '_, '_>,
    decl_url: &Url,
    decl: &DeclarationItem,
    preparsed_sig: Option<&SignatureInfo>,
    call_info: &CallInfo,
    inferred_arg_types: Option<&[Option<KotlinType>]>,
) -> Option<KotlinType> {
    let owned_sig = preparsed_sig
        .is_none()
        .then(|| SignatureInfo::from_decl(decl))
        .flatten();
    let sig_info = preparsed_sig.or(owned_sig.as_ref());

    if let Some(sig) = decl.signature.as_deref()
        && let Some(ret) = sig_info
            .and_then(|info| info.return_type.clone())
            .or_else(|| extract_return_type_from_signature(sig).and_then(|s| KotlinType::parse(&s)))
            .or_else(|| {
                super::lambda_call_candidate::infer_decl_single_expression_return_type(
                    ctx.index,
                    decl_url,
                    decl,
                    sig_info,
                    ctx.depth + 1,
                )
            })
    {
        let index = ctx.index;
        let solved = solve_call_decl_info_return_type_traced(
            ctx,
            decl,
            sig_info,
            Some(&ret),
            None,
            call_info,
            inferred_arg_types,
        );
        return Some(qualify_type(index, decl_url, &solved));
    }

    let in_memory = (decl_url == ctx.current_url)
        .then(|| {
            infer_single_expression_with_root(
                ctx.index,
                decl_url,
                decl,
                ctx.source,
                ctx.root,
                ctx.depth + 1,
            )
        })
        .flatten();
    let single_expr = in_memory.or_else(|| {
        crate::indexer::is_source_url(decl_url)
            .then(|| ctx.index.get_file_source(decl_url))
            .flatten()
            .and_then(|src| {
                infer_single_expression_function_return_type(
                    ctx.index,
                    decl_url,
                    decl,
                    &src,
                    ctx.depth + 1,
                )
            })
    });
    single_expr.or_else(|| (decl.kind == SymbolKind::FUNCTION).then_some(KotlinType::UNIT))
}
