use rayon::iter::{IntoParallelIterator, ParallelIterator};
use tower_lsp::lsp_types::{Location, Url};
use tree_sitter::Node;

use super::filter::{
    ContainerFilterContext, is_file_candidate_before_read, is_file_candidate_with_context,
};
use super::hierarchy::check_candidate_node;
use super::target::{ReferenceTarget, is_position_in_range};
use super::{
    MAX_SLOWEST_OCCURRENCES, OccurrenceTiming, ReferenceQuery, merge_top_slowest,
    should_record_slowest,
};
use crate::indexer::{WorkspaceIndex, is_source_url};
use crate::parser::{extract_identifier_text, parse_source};
use crate::position::node_to_range;

fn resolve_target_scope<'a>(
    index: &'a WorkspaceIndex,
    target: &ReferenceTarget,
) -> (Option<&'a str>, bool) {
    let Some(file_symbols) = index.files.get(&target.location.uri) else {
        return (None, false);
    };
    let pkg = file_symbols.package_name.as_deref();
    let decl = file_symbols.declarations.iter().find(|d| {
        d.selection_range == target.location.range
            || (d.name == target.name && is_position_in_range(target.location.range.start, d.range))
    });
    (pkg, decl.is_some_and(|d| d.container_name.is_none()))
}

fn find_private_references(
    query: &ReferenceQuery<'_>,
    target: &ReferenceTarget,
) -> (Vec<Location>, Vec<OccurrenceTiming>) {
    if target.location.uri == *query.current_url {
        return scan_file_for_references(
            query.index,
            query.include_declaration,
            target,
            query.current_url,
            query.source,
            query.root,
            query.track_slowest,
        );
    }
    let Some(source) = query.index.get_file_source(&target.location.uri) else {
        return (Vec::new(), Vec::new());
    };
    scan_file_for_references(
        query.index,
        query.include_declaration,
        target,
        &target.location.uri,
        &source,
        None,
        query.track_slowest,
    )
}

fn scan_remote_files(
    query: &ReferenceQuery<'_>,
    target: &ReferenceTarget,
    target_pkg: Option<&str>,
    is_top_level: bool,
    other_urls: Vec<&Url>,
    filter_ctx: &ContainerFilterContext,
) -> (Vec<Location>, Vec<OccurrenceTiming>) {
    let candidate_files = other_urls.into_par_iter().filter_map(|candidate_url| {
        if !is_file_candidate_before_read(
            query.index,
            candidate_url,
            target,
            target_pkg,
            is_top_level,
        ) {
            return None;
        }
        let source = query.index.get_file_source(candidate_url)?;
        if is_file_candidate_with_context(
            query.index,
            candidate_url,
            target,
            target_pkg,
            is_top_level,
            &source,
            filter_ctx,
        ) {
            Some((candidate_url, source))
        } else {
            None
        }
    });

    if query.track_slowest {
        let file_results: Vec<(Vec<Location>, Vec<OccurrenceTiming>)> = candidate_files
            .map(|(candidate_url, source)| {
                scan_file_for_references(
                    query.index,
                    query.include_declaration,
                    target,
                    candidate_url,
                    &source,
                    None,
                    true,
                )
            })
            .collect();

        let mut all_locations = Vec::new();
        let mut top_slowest = Vec::new();
        for (file_locs, file_timings) in file_results {
            all_locations.extend(file_locs);
            merge_top_slowest(&mut top_slowest, file_timings, MAX_SLOWEST_OCCURRENCES);
        }
        (all_locations, top_slowest)
    } else {
        let all_locations: Vec<Location> = candidate_files
            .flat_map(|(candidate_url, source)| {
                scan_file_for_references(
                    query.index,
                    query.include_declaration,
                    target,
                    candidate_url,
                    &source,
                    None,
                    false,
                )
                .0
            })
            .collect();
        (all_locations, Vec::new())
    }
}

pub fn find_workspace_references(
    query: &ReferenceQuery<'_>,
    target: &ReferenceTarget,
) -> (Vec<Location>, Vec<OccurrenceTiming>) {
    if target.is_private {
        return find_private_references(query, target);
    }

    let (target_pkg, is_top_level) = resolve_target_scope(query.index, target);
    let filter_ctx = ContainerFilterContext::build(query.index, target);

    let other_urls: Vec<&Url> = query
        .index
        .files
        .keys()
        .filter(|candidate_url| {
            candidate_url.scheme() == "file"
                && is_source_url(candidate_url)
                && *candidate_url != query.current_url
        })
        .collect();

    let (mut results, mut slowest) = if is_file_candidate_with_context(
        query.index,
        query.current_url,
        target,
        target_pkg,
        is_top_level,
        query.source,
        &filter_ctx,
    ) {
        scan_file_for_references(
            query.index,
            query.include_declaration,
            target,
            query.current_url,
            query.source,
            query.root,
            query.track_slowest,
        )
    } else {
        (Vec::new(), Vec::new())
    };

    let (remote_results, remote_slowest) = scan_remote_files(
        query,
        target,
        target_pkg,
        is_top_level,
        other_urls,
        &filter_ctx,
    );

    results.extend(remote_results);
    if query.track_slowest {
        merge_top_slowest(&mut slowest, remote_slowest, MAX_SLOWEST_OCCURRENCES);
    }
    (results, slowest)
}

fn scan_file_for_references(
    index: &WorkspaceIndex,
    include_declaration: bool,
    target: &ReferenceTarget,
    cand_url: &Url,
    source: &str,
    file_root_opt: Option<Node<'_>>,
    track_slowest: bool,
) -> (Vec<Location>, Vec<OccurrenceTiming>) {
    let parsed_tree;
    let file_root = if let Some(root) = file_root_opt {
        root
    } else {
        let Some(tree) = parse_source(source) else {
            return (Vec::new(), Vec::new());
        };
        parsed_tree = tree;
        parsed_tree.root_node()
    };

    let mut candidate_nodes = Vec::new();
    collect_matching_identifiers(file_root, &target.name, source, &mut candidate_nodes);

    let mut results = Vec::new();
    let mut slowest = Vec::new();

    for &cand_node in &candidate_nodes {
        let cand_start = if track_slowest {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let before_count = results.len();

        check_candidate_node(
            index,
            include_declaration,
            target,
            cand_url,
            cand_node,
            source,
            file_root,
            &mut results,
        );

        if let Some(start) = cand_start {
            let elapsed = start.elapsed();
            if should_record_slowest(&slowest, elapsed) {
                let matched = results.len() > before_count;
                let range = node_to_range(&cand_node);
                merge_top_slowest(
                    &mut slowest,
                    [OccurrenceTiming {
                        uri: cand_url.clone(),
                        range,
                        elapsed,
                        matched,
                    }],
                    MAX_SLOWEST_OCCURRENCES,
                );
            }
        }
    }
    (results, slowest)
}

pub(crate) fn collect_matching_identifiers<'a>(
    root: Node<'a>,
    target_name: &str,
    source: &'a str,
    candidates: &mut Vec<Node<'a>>,
) {
    let ids = crate::syntax::kind::common_kind_ids();
    let target_len = target_name.len();
    let mut cursor = root.walk();

    loop {
        let node = cursor.node();
        let kind_id = node.kind_id();
        let mut skip_children = false;

        if kind_id == ids.line_comment
            || kind_id == ids.multiline_comment
            || kind_id == ids.package_header
        {
            skip_children = true;
        } else {
            let is_leaf_ident = kind_id == ids.simple_identifier
                || kind_id == ids.type_identifier
                || kind_id == ids.interpolated_identifier;
            if is_leaf_ident || kind_id == ids.identifier {
                let byte_len = node.end_byte().saturating_sub(node.start_byte());
                if byte_len >= target_len
                    && extract_identifier_text(&node, source) == Some(target_name)
                {
                    candidates.push(node);
                }
                skip_children = is_leaf_ident;
            }
        }

        if !skip_children && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

pub fn deduplicate_locations(mut locations: Vec<Location>) -> Vec<Location> {
    locations.sort_by(|a, b| {
        a.uri
            .as_str()
            .cmp(b.uri.as_str())
            .then_with(|| a.range.start.line.cmp(&b.range.start.line))
            .then_with(|| a.range.start.character.cmp(&b.range.start.character))
            .then_with(|| a.range.end.line.cmp(&b.range.end.line))
            .then_with(|| a.range.end.character.cmp(&b.range.end.character))
    });
    locations.dedup_by(|a, b| a.uri == b.uri && a.range == b.range);
    locations
}
