use tower_lsp::lsp_types::{SymbolKind, Url};

use tree_sitter::Node;

use super::context::InferenceContext;
pub use super::lambda_call_candidate::{
    solve_decl_higher_order_call, solve_sig_info_higher_order_call,
};
use super::lambda_call_extension::{
    collect_ranked_extension_candidates, is_callable_function_decl,
};
use super::lambda_call_solve::{
    extract_explicit_type_args_from_call, infer_builder_lambda_receiver,
};
use super::lambda_return::{
    extract_callee_from_ast, find_call_node, find_call_with_lambda, find_lambda_node_and_arg_idx,
    infer_call_lambda_return_type,
};
use super::overload::TypedCandidate;
use super::qualification::is_declaration_visible;
use super::signature::SignatureInfo;
use super::types::KotlinType;
use crate::indexer::WorkspaceIndex;
use crate::parser::parse_source;

/// Check if expression is a call containing a lambda (e.g. `remember { ... }` or `map { ... }`)
pub fn is_call_with_lambda(expr: &str) -> bool {
    let clean = expr.trim();
    clean.ends_with('}') && clean.contains('{')
}

pub(crate) struct HigherOrderCallTarget<'a> {
    pub call_node: Node<'a>,
    pub lambda_node: Node<'a>,
    pub arg_idx: usize,
    pub callee: &'a str,
    pub call_source: &'a str,
    pub call_root: Node<'a>,
    pub extensions_only: bool,
}

/// Resolve return type of a higher-order function call with a lambda
pub fn resolve_higher_order_call(
    ctx: InferenceContext<'_, '_, '_>,
    receiver_type: Option<&KotlinType>,
    call_expr: &str,
) -> Option<KotlinType> {
    if ctx.depth > super::MAX_INFERENCE_DEPTH {
        return None;
    }
    let call_tree = parse_source(call_expr)?;
    let call_root = call_tree.root_node();
    let (call_node, lambda_node, arg_idx) = find_call_with_lambda(call_root).or_else(|| {
        let call_node = find_call_node(call_root)?;
        let (lambda_node, arg_idx) = find_lambda_node_and_arg_idx(call_root)?;
        Some((call_node, lambda_node, arg_idx))
    })?;
    let callee = extract_callee_from_ast(call_node, call_expr)?;
    resolve_higher_order_call_node(
        ctx,
        receiver_type,
        &HigherOrderCallTarget {
            call_node,
            lambda_node,
            arg_idx,
            callee,
            call_source: call_expr,
            call_root,
            extensions_only: false,
        },
    )
}

pub(crate) fn resolve_higher_order_call_node(
    mut ctx: InferenceContext<'_, '_, '_>,
    receiver_type: Option<&KotlinType>,
    target: &HigherOrderCallTarget<'_>,
) -> Option<KotlinType> {
    if ctx.depth > super::MAX_INFERENCE_DEPTH {
        return None;
    }
    let explicit_type_args = extract_explicit_type_args_from_call(
        target.call_node,
        target.call_source,
        ctx.index,
        ctx.current_url,
    );
    let value_args =
        super::lambda_ast::extract_call_argument_expressions(target.call_node, target.call_source);
    let is_trailing = crate::syntax::ast_call_view::AstCallView::from_node(target.call_node)
        .and_then(|view| view.trailing_lambda)
        .is_some_and(|tl| {
            tl.start_byte() <= target.lambda_node.start_byte()
                && target.lambda_node.end_byte() <= tl.end_byte()
        })
        || target.arg_idx >= value_args.len();

    let expected_fn =
        super::scope_enclosing_lambda::resolve_lambda_signature_for_receiver_with_mode(
            ctx.reborrow(),
            receiver_type,
            target.callee,
            &explicit_type_args,
            &value_args,
            target.arg_idx,
            is_trailing,
            target.extensions_only,
        );

    let lambda_ret = if let Some(KotlinType::Function {
        receiver: fn_rec,
        return_type,
        ..
    }) = expected_fn.as_ref()
        && return_type.is_unit()
    {
        infer_builder_lambda_receiver(
            ctx.reborrow(),
            target.lambda_node,
            target.call_source,
            fn_rec.as_deref(),
        )
        .or(Some(KotlinType::UNIT))
    } else {
        infer_call_lambda_return_type(
            ctx.reborrow(),
            target.lambda_node,
            target.call_source,
            target.call_root,
            expected_fn.as_ref(),
        )
    };

    let dispatch = HigherOrderDispatch {
        callee: target.callee,
        explicit_type_args: &explicit_type_args,
        lambda_ret: lambda_ret.as_ref(),
        arg_idx: target.arg_idx,
        is_trailing,
        extensions_only: target.extensions_only,
    };
    dispatch_higher_order_call(&ctx, receiver_type, &dispatch)
}

struct HigherOrderDispatch<'a> {
    callee: &'a str,
    explicit_type_args: &'a [KotlinType],
    lambda_ret: Option<&'a KotlinType>,
    arg_idx: usize,
    is_trailing: bool,
    extensions_only: bool,
}

fn dispatch_higher_order_call(
    ctx: &InferenceContext<'_, '_, '_>,
    receiver_type: Option<&KotlinType>,
    dispatch: &HigherOrderDispatch<'_>,
) -> Option<KotlinType> {
    if let Some(rec) = receiver_type {
        return resolve_member_higher_order(ctx.index, ctx.current_url, rec, dispatch);
    }
    if let Some(res) = resolve_toplevel_higher_order(ctx.index, ctx.current_url, dispatch) {
        return Some(res);
    }
    let implicit_dispatch = HigherOrderDispatch {
        extensions_only: false,
        ..*dispatch
    };
    for implicit_rec in super::scope_stack::collect_implicit_receivers(
        ctx.index,
        ctx.current_url,
        ctx.pos,
        ctx.source,
        ctx.root,
        ctx.depth,
    ) {
        if let Some(res) = resolve_member_higher_order(
            ctx.index,
            ctx.current_url,
            &implicit_rec,
            &implicit_dispatch,
        ) {
            return Some(res);
        }
    }
    None
}

fn resolve_container_higher_order(
    index: &WorkspaceIndex,
    current_url: &Url,
    receiver_type: &KotlinType,
    dispatch: &HigherOrderDispatch<'_>,
) -> Option<KotlinType> {
    let clean_container = receiver_type.base_name();
    let candidate_containers =
        super::member_ranking::collect_candidate_containers_with_origin(clean_container, index);

    for candidate_container in &candidate_containers {
        let Some(decls) = index
            .container_to_decls
            .get(candidate_container.lookup_key.as_str())
        else {
            continue;
        };
        for (url, decl) in decls.iter().filter(|(u, d)| {
            d.name == dispatch.callee
                && super::member_ranking::matches_container_origin(
                    index,
                    current_url,
                    candidate_container,
                    u.as_ref(),
                    d.as_ref(),
                )
        }) {
            if !is_callable_function_decl(decl) || (decl.is_private && url.as_ref() != current_url)
            {
                continue;
            }
            let candidate = TypedCandidate::new(decl);
            if candidate.sig_info.receiver.is_some() {
                continue;
            }
            if let Some(res) = solve_decl_higher_order_call(
                index,
                decl,
                url.as_ref(),
                &candidate.sig_info,
                Some(receiver_type),
                dispatch.explicit_type_args,
                dispatch.lambda_ret,
                dispatch.arg_idx,
                dispatch.is_trailing,
            ) {
                return Some(res);
            }
        }
    }
    None
}

fn resolve_member_higher_order(
    index: &WorkspaceIndex,
    current_url: &Url,
    receiver_type: &KotlinType,
    dispatch: &HigherOrderDispatch<'_>,
) -> Option<KotlinType> {
    if !dispatch.extensions_only
        && let Some(res) =
            resolve_container_higher_order(index, current_url, receiver_type, dispatch)
    {
        return Some(res);
    }

    for candidate in
        collect_ranked_extension_candidates(index, current_url, receiver_type, dispatch.callee)
    {
        if let Some(res) = solve_decl_higher_order_call(
            index,
            candidate.decl,
            candidate.url,
            &candidate.sig_info,
            Some(receiver_type),
            dispatch.explicit_type_args,
            dispatch.lambda_ret,
            dispatch.arg_idx,
            dispatch.is_trailing,
        ) {
            return Some(res);
        }
    }

    if let Some(builtin_sig) = super::scope_lambda::get_builtin_scope_function(dispatch.callee)
        && let Some(sig_info) = SignatureInfo::parse(builtin_sig)
    {
        return solve_sig_info_higher_order_call(
            index,
            current_url,
            &sig_info,
            Some(receiver_type),
            dispatch.explicit_type_args,
            dispatch.lambda_ret,
            dispatch.arg_idx,
            false,
            dispatch.is_trailing,
        );
    }
    None
}

fn resolve_toplevel_higher_order(
    index: &WorkspaceIndex,
    current_url: &Url,
    dispatch: &HigherOrderDispatch<'_>,
) -> Option<KotlinType> {
    if let Some(decls) = index.name_to_decls.get(dispatch.callee) {
        for (url, decl) in decls {
            if decl.container_name.is_none()
                && decl.kind == SymbolKind::FUNCTION
                && is_declaration_visible(index, current_url, url.as_ref(), decl)
            {
                let candidate = TypedCandidate::new(decl);
                if candidate.sig_info.receiver.is_none()
                    && let Some(res) = solve_decl_higher_order_call(
                        index,
                        decl,
                        url.as_ref(),
                        &candidate.sig_info,
                        None,
                        dispatch.explicit_type_args,
                        dispatch.lambda_ret,
                        dispatch.arg_idx,
                        dispatch.is_trailing,
                    )
                {
                    return Some(res);
                }
            }
        }
    }

    if let Some(builtin_sig) = super::scope_lambda::get_builtin_scope_function(dispatch.callee)
        && let Some(sig_info) = SignatureInfo::parse(builtin_sig)
        && sig_info.receiver.is_none()
    {
        return solve_sig_info_higher_order_call(
            index,
            current_url,
            &sig_info,
            None,
            dispatch.explicit_type_args,
            dispatch.lambda_ret,
            dispatch.arg_idx,
            false,
            dispatch.is_trailing,
        );
    }
    None
}
