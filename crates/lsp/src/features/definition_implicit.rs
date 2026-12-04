use tower_lsp::lsp_types::{Location, Position, SymbolKind, Url};
use tree_sitter::Node;

use super::definition::DefinitionQuery;
use super::definition_global::{
    find_global_fallback_definition, find_imported_or_same_package_definition,
};
use super::definition_local::{collect_indexed_containers_at_pos, find_current_file_definition};
use super::definition_match::{is_preferred_match, matches_context_role, pick_best_match};
use super::definition_receiver::collect_container_member_decls;
use super::receiver_type::ContainerLookupOptions;
use crate::indexer::{DeclarationItem, DeclarationRef, WorkspaceIndex, is_source_url};
use crate::inference::overload::{OverloadScore, TypedCandidate, score_typed_candidate};
use crate::inference::{KotlinType, ScopeContext, ScopeReceiverKind};
use crate::syntax::ast_call_view::{ParsedCallArg, parse_call_arg};

enum ImplicitReceiverMatch {
    Exact(Location),
    Partial(Location),
    None,
}

enum SingleReceiverMatch<'a> {
    Exact(Location),
    Partial(&'a DeclarationRef, OverloadScore),
    None,
}

fn is_extension_visible(
    index: &WorkspaceIndex,
    current_url: &Url,
    decl_url: &Url,
    decl: &DeclarationItem,
    has_extension_receiver: bool,
) -> bool {
    !has_extension_receiver
        || crate::inference::qualification::is_declaration_visible(
            index,
            current_url,
            decl_url,
            decl,
        )
}

fn is_callable_typed_candidate(candidate: &TypedCandidate<'_>) -> bool {
    matches!(
        candidate.decl.kind,
        SymbolKind::FUNCTION | SymbolKind::METHOD | SymbolKind::CONSTRUCTOR
    ) || (matches!(
        candidate.decl.kind,
        SymbolKind::PROPERTY | SymbolKind::VARIABLE
    ) && matches!(
        candidate.sig_info.return_type,
        Some(KotlinType::Function { .. })
    ))
}

fn match_single_implicit_receiver<'a>(
    index: &WorkspaceIndex,
    matching: Vec<&'a DeclarationRef>,
    query: &DefinitionQuery<'_>,
    call_args: &[ParsedCallArg],
) -> SingleReceiverMatch<'a> {
    if !query.is_call {
        let visible_role_matching = matching.into_iter().filter(|(url, decl)| {
            matches_context_role(decl.kind, false)
                && is_extension_visible(
                    index,
                    query.current_url,
                    url.as_ref(),
                    decl,
                    crate::inference::signature::SignatureInfo::from_decl(decl)
                        .is_some_and(|info| info.receiver.is_some()),
                )
        });
        return match pick_best_match(visible_role_matching, false) {
            Some(loc) => SingleReceiverMatch::Exact(loc),
            None => SingleReceiverMatch::None,
        };
    }

    if query.is_callable_ref {
        let visible_ref_matching = matching.into_iter().filter(|(url, decl)| {
            is_extension_visible(
                index,
                query.current_url,
                url.as_ref(),
                decl,
                crate::inference::signature::SignatureInfo::from_decl(decl)
                    .is_some_and(|info| info.receiver.is_some()),
            )
        });
        return match pick_best_match(visible_ref_matching, true) {
            Some(loc) => SingleReceiverMatch::Exact(loc),
            None => SingleReceiverMatch::None,
        };
    }

    let mut best_for_receiver: Option<(&DeclarationRef, OverloadScore)> = None;
    for cand in matching {
        let typed = TypedCandidate::new(cand.1.as_ref());
        if !is_extension_visible(
            index,
            query.current_url,
            cand.0.as_ref(),
            cand.1.as_ref(),
            typed.sig_info.receiver.is_some(),
        ) || !is_callable_typed_candidate(&typed)
        {
            continue;
        }
        let is_src = is_source_url(&cand.0);
        if let Some(score) =
            score_typed_candidate(&typed, is_src, call_args, query.inferred_types, index)
            && is_preferred_match(cand, score, best_for_receiver, None)
        {
            best_for_receiver = Some((cand, score));
        }
    }

    match best_for_receiver {
        Some((cand, score)) if score.is_strict_match() => {
            SingleReceiverMatch::Exact(Location::new((*cand.0).clone(), cand.1.selection_range))
        }
        Some((cand, score)) => SingleReceiverMatch::Partial(cand, score),
        None => SingleReceiverMatch::None,
    }
}

fn find_implicit_receiver_member_definition(
    index: &WorkspaceIndex,
    scope_ctx: &ScopeContext<'_>,
    query: &DefinitionQuery<'_>,
) -> ImplicitReceiverMatch {
    let current_pkg = index
        .files
        .get(query.current_url)
        .and_then(|file_symbols| file_symbols.package_name.as_deref());
    let call_args: Vec<_> = query
        .raw_args
        .iter()
        .map(|arg| parse_call_arg(arg))
        .collect();
    let mut best_partial: Option<(&DeclarationRef, OverloadScore)> = None;

    for receiver in &scope_ctx.receivers {
        let lookup_opts = ContainerLookupOptions {
            include_companion: receiver.kind == ScopeReceiverKind::ClassBody,
            include_nested_objects: false,
        };
        let matching = collect_container_member_decls(
            index,
            query.current_url,
            current_pkg,
            receiver.type_ref.base_name(),
            query.symbol_name,
            lookup_opts,
            true,
        );
        if matching.is_empty() {
            continue;
        }
        match match_single_implicit_receiver(index, matching, query, &call_args) {
            SingleReceiverMatch::Exact(loc) => return ImplicitReceiverMatch::Exact(loc),
            SingleReceiverMatch::Partial(cand, score)
                if is_preferred_match(cand, score, best_partial, None) =>
            {
                best_partial = Some((cand, score));
            }
            SingleReceiverMatch::Partial(..) | SingleReceiverMatch::None => {}
        }
    }

    match best_partial {
        Some((cand, _)) => {
            ImplicitReceiverMatch::Partial(Location::new((*cand.0).clone(), cand.1.selection_range))
        }
        None => ImplicitReceiverMatch::None,
    }
}

fn is_declaration_visible_in_scope<'a>(
    index: &'a WorkspaceIndex,
    current_url: &'a Url,
    root: Option<Node<'a>>,
    pos: Position,
    source: &'a str,
    scope_ctx: Option<&'a ScopeContext<'a>>,
) -> impl Fn(&DeclarationItem) -> bool + 'a {
    let cell: std::cell::OnceCell<Vec<String>> = std::cell::OnceCell::new();
    move |decl: &DeclarationItem| {
        if decl.kind == SymbolKind::CONSTRUCTOR {
            return true;
        }
        let Some(ref container) = decl.container_name else {
            return true;
        };
        let visible_containers = cell.get_or_init(|| {
            let mut containers: Vec<String> = if scope_ctx.is_some() {
                crate::inference::scope_function::collect_visible_containers_from_scope(
                    index, scope_ctx, root, pos, source,
                )
            } else {
                crate::inference::scope_function::collect_visible_containers_with_url(
                    index,
                    current_url,
                    root,
                    pos,
                    source,
                )
            }
            .into_iter()
            .map(|enclosing| {
                enclosing
                    .split('<')
                    .next()
                    .unwrap_or(&enclosing)
                    .trim()
                    .to_string()
            })
            .collect();
            if let Some(file_syms) = index.files.get(current_url) {
                collect_indexed_containers_at_pos(file_syms, pos, &mut containers);
            }
            containers
        });
        visible_containers.iter().any(|enclosing_class| {
            crate::syntax::hierarchy::containers_match(enclosing_class, container.as_str())
        })
    }
}

fn build_unqualified_scope_context<'a>(
    target_node: Option<Node<'a>>,
    query: &DefinitionQuery<'a>,
) -> Option<ScopeContext<'a>> {
    let is_decl_name = target_node
        .as_ref()
        .is_some_and(super::references::is_declaration_name_node);
    if is_decl_name {
        return None;
    }
    let root_node = query.root?;
    Some(crate::inference::build_scope_context(
        query.index,
        query.current_url,
        query.pos,
        query.source,
        root_node,
        0,
    ))
}

pub fn resolve_unqualified_definition(
    target_node: Option<Node>,
    query: &DefinitionQuery<'_>,
) -> Option<Location> {
    let scope_ctx = build_unqualified_scope_context(target_node, query);

    let mut implicit_fallback = None;
    if let Some(ref ctx) = scope_ctx {
        match find_implicit_receiver_member_definition(query.index, ctx, query) {
            ImplicitReceiverMatch::Exact(loc) => return Some(loc),
            ImplicitReceiverMatch::Partial(loc) => implicit_fallback = Some(loc),
            ImplicitReceiverMatch::None => {}
        }
    }

    let current_file = query.index.files.get(query.current_url);
    let is_visible = is_declaration_visible_in_scope(
        query.index,
        query.current_url,
        query.root,
        query.pos,
        query.source,
        scope_ctx.as_ref(),
    );

    let mut current_file_fallback = None;
    if let Some((loc, is_strict)) = find_current_file_definition(current_file, query, &is_visible) {
        if is_strict {
            return Some(loc);
        }
        current_file_fallback = Some(loc);
    }

    let mut imported_fallback = None;
    if let Some((loc, is_strict)) = find_imported_or_same_package_definition(
        query.index,
        current_file,
        query.symbol_name,
        query.is_call,
        query.raw_args,
        query.inferred_types,
        &is_visible,
        query.target_location,
    ) {
        if is_strict || query.is_callable_ref {
            return Some(loc);
        }
        imported_fallback = Some(loc);
    }

    implicit_fallback
        .or(current_file_fallback)
        .or(imported_fallback)
        .or_else(|| {
            find_global_fallback_definition(
                query.index,
                query.symbol_name,
                query.is_call,
                query.raw_args,
                query.inferred_types,
                &is_visible,
                query.target_location,
            )
        })
}
