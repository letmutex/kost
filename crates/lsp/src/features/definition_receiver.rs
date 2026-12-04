use tower_lsp::lsp_types::{Location, Position, Url};
use tree_sitter::Node;

use super::definition_match::{pick_best_match, pick_best_match_with_overload};
use super::receiver_type::{
    ContainerLookupOptions, collect_type_containers_with_opts, resolve_receiver_type,
};
use crate::indexer::{DeclarationRef, WorkspaceIndex};
use crate::inference::KotlinType;

/// Query parameters for resolving receiver members.
///
/// Note: `target_location` tie-breaking is intentionally omitted here because receiver
/// members are scoped strictly by container type and package locality. Allowing a cross-file
/// target location tie-breaker would override package sorting and falsely hijack local class
/// members when unrelated classes in different packages share simple container names.
pub struct ReceiverMemberQuery<'a> {
    pub current_url: &'a Url,
    pub symbol_name: &'a str,
    pub pos: Position,
    pub source: &'a str,
    pub root: Option<Node<'a>>,
    pub receiver: &'a str,
    pub receiver_node: Option<Node<'a>>,
    pub is_call: bool,
    pub raw_args: &'a [&'a str],
    pub inferred_types: &'a [Option<KotlinType>],
}

fn receiver_member_sort_rank(
    index: &WorkspaceIndex,
    current_url: &Url,
    current_pkg: Option<&str>,
    url: &Url,
    is_expect: bool,
) -> u8 {
    let in_same_pkg = url == current_url
        || current_pkg.is_some_and(|pkg| {
            index
                .files
                .get(url)
                .and_then(|file_symbols| file_symbols.package_name.as_deref())
                == Some(pkg)
        });
    if in_same_pkg {
        if is_expect {
            0
        } else if url == current_url {
            1
        } else {
            2
        }
    } else if is_expect {
        3
    } else {
        4
    }
}

pub(crate) fn collect_container_member_decls<'a>(
    index: &'a WorkspaceIndex,
    current_url: &Url,
    current_pkg: Option<&str>,
    container_type: &str,
    symbol_name: &str,
    lookup_opts: ContainerLookupOptions,
    exclude_other_file_private: bool,
) -> Vec<&'a DeclarationRef> {
    let containers = collect_type_containers_with_opts(index, container_type, lookup_opts);
    let mut all_matching = Vec::new();
    for container in &containers {
        let Some(decls) = index.container_to_decls.get(container.as_str()) else {
            continue;
        };
        let mut matching: Vec<_> = decls
            .iter()
            .filter(|(url, decl)| {
                decl.name == symbol_name
                    && (!exclude_other_file_private
                        || !decl.is_private
                        || url.as_ref() == current_url)
            })
            .collect();
        if matching.is_empty() {
            continue;
        }
        matching.sort_by_key(|(url, decl)| {
            receiver_member_sort_rank(
                index,
                current_url,
                current_pkg,
                url.as_ref(),
                decl.is_expect,
            )
        });
        all_matching.extend(matching);
    }
    all_matching
}

pub fn find_receiver_member_definition(
    index: &WorkspaceIndex,
    query: ReceiverMemberQuery<'_>,
) -> Option<Location> {
    let container_type = if let Some(rec_node) = query.receiver_node {
        crate::features::receiver_type::resolve_receiver_node_type(
            index,
            query.current_url,
            rec_node,
            query.source,
            query.root,
        )
    } else {
        None
    }
    .or_else(|| {
        resolve_receiver_type(
            index,
            query.current_url,
            query.receiver,
            query.pos,
            query.source,
            query.root,
        )
    })?;
    let current_file = index.files.get(query.current_url);
    let current_pkg = current_file.and_then(|file_symbols| file_symbols.package_name.as_deref());
    let all_matching = collect_container_member_decls(
        index,
        query.current_url,
        current_pkg,
        &container_type,
        query.symbol_name,
        ContainerLookupOptions {
            include_companion: true,
            include_nested_objects: true,
        },
        false,
    );

    if !all_matching.is_empty() {
        return pick_best_match_with_overload(
            all_matching.into_iter(),
            query.is_call,
            query.raw_args,
            query.inferred_types,
            index,
            None,
        );
    }
    None
}

pub fn find_decl_in_package(
    index: &WorkspaceIndex,
    receiver: &str,
    symbol_name: &str,
    is_call: bool,
) -> Option<Location> {
    if let Some(decls) = index.name_to_decls.get(symbol_name)
        && let Some(loc) = pick_best_match(
            decls.iter().filter(|(url, decl)| {
                !decl.is_private
                    && index
                        .files
                        .get(url.as_ref())
                        .and_then(|file_syms| file_syms.package_name.as_deref())
                        == Some(receiver)
            }),
            is_call,
        )
    {
        return Some(loc);
    }
    if let Some((pkg, class_name)) = receiver.rsplit_once('.')
        && let Some(decls) = index.name_to_decls.get(symbol_name)
        && let Some(loc) = pick_best_match(
            decls.iter().filter(|(url, decl)| {
                !decl.is_private
                    && decl.container_name.as_deref() == Some(class_name)
                    && index
                        .files
                        .get(url.as_ref())
                        .and_then(|file_syms| file_syms.package_name.as_deref())
                        == Some(pkg)
            }),
            is_call,
        )
    {
        return Some(loc);
    }
    None
}
