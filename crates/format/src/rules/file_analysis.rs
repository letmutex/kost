use ahash::AHashSet;
use smol_str::SmolStr;
use std::sync::LazyLock;
use tree_sitter::Node;

use crate::rules::imports::{
    derive_short_name, extract_all_kdoc_references_filtered, extract_import_target,
    is_operator_name,
};

struct AnalysisKindIds {
    package_header: u16,
    import_list: u16,
    import_header: u16,
    simple_identifier: u16,
    type_identifier: u16,
    identifier: u16,
    semicolon: u16,
}

static ANALYSIS_KIND_IDS: LazyLock<AnalysisKindIds> = LazyLock::new(|| {
    let language = crate::engine::kotlin_language();
    let ids = AnalysisKindIds {
        package_header: language.id_for_node_kind("package_header", true),
        import_list: language.id_for_node_kind("import_list", true),
        import_header: language.id_for_node_kind("import_header", true),
        simple_identifier: language.id_for_node_kind("simple_identifier", true),
        type_identifier: language.id_for_node_kind("type_identifier", true),
        identifier: language.id_for_node_kind("identifier", true),
        semicolon: language.id_for_node_kind(";", false),
    };
    debug_assert_ne!(ids.package_header, 0);
    debug_assert_ne!(ids.import_list, 0);
    debug_assert_ne!(ids.import_header, 0);
    debug_assert_ne!(ids.simple_identifier, 0);
    debug_assert_ne!(ids.type_identifier, 0);
    debug_assert_ne!(ids.identifier, 0);
    debug_assert_ne!(ids.semicolon, 0);
    ids
});

fn collect_import_candidates(import_lists: &[Node<'_>], source: &str) -> AHashSet<SmolStr> {
    let mut candidates = AHashSet::new();
    for &import_list in import_lists {
        let mut cursor = import_list.walk();
        for child in import_list.children(&mut cursor) {
            if crate::engine::node_kind(child) != "import_header" {
                continue;
            }
            let Some((_, full_path, alias, is_wildcard)) = extract_import_target(child, source)
            else {
                continue;
            };
            if is_wildcard {
                continue;
            }
            let short_name = derive_short_name(&full_path, alias.as_deref(), false);
            if !short_name.is_empty() && !is_operator_name(&short_name) {
                candidates.insert(SmolStr::new(short_name));
            }
        }
    }
    candidates
}

fn collect_semis_in_subtree(
    root: Node<'_>,
    semicolon_id: u16,
    redundant_semis: &mut AHashSet<usize>,
) {
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if node.kind_id() == semicolon_id && !node.is_named() {
            if crate::rules::semicolons::is_redundant_semicolon(node) {
                redundant_semis.insert(node.start_byte());
            }
        } else if cursor.goto_first_child() {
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

/// Single-pass AST analysis collecting referenced imported identifiers and redundant semicolons.
pub(crate) fn collect_file_analysis<'a>(
    root: Node<'_>,
    source: &'a str,
    import_lists: &[Node<'_>],
    check_unused_imports: bool,
) -> (AHashSet<&'a str>, AHashSet<usize>) {
    let mut candidates = if check_unused_imports && !import_lists.is_empty() {
        collect_import_candidates(import_lists, source)
    } else {
        AHashSet::new()
    };
    let check_semis = source.contains(';');

    let mut used: AHashSet<&'a str> = if candidates.is_empty() {
        AHashSet::new()
    } else {
        AHashSet::with_capacity(candidates.len())
    };
    let mut redundant_semis = AHashSet::new();

    if !candidates.is_empty() {
        extract_all_kdoc_references_filtered(source, &mut used, &mut candidates);
    }

    if candidates.is_empty() && !check_semis {
        return (used, redundant_semis);
    }

    walk_ast_for_analysis(
        root,
        source,
        check_semis,
        &mut candidates,
        &mut used,
        &mut redundant_semis,
    );
    (used, redundant_semis)
}

fn try_record_candidate_identifier<'a>(
    node: Node<'_>,
    source: &'a str,
    candidates: &mut AHashSet<SmolStr>,
    used: &mut AHashSet<&'a str>,
) {
    if let Some(slice) = source.get(node.start_byte()..node.end_byte()) {
        let clean = slice.trim().trim_matches('`');
        if !clean.is_empty() && !clean.contains('.') && candidates.remove(clean) {
            used.insert(clean);
        }
    }
}

fn try_record_backtick_identifier<'a>(
    node: Node<'_>,
    source: &'a str,
    bytes: &[u8],
    candidates: &mut AHashSet<SmolStr>,
    used: &mut AHashSet<&'a str>,
) {
    if bytes.get(node.start_byte()) != Some(&b'`') {
        return;
    }
    if let Some(slice) = source.get(node.start_byte()..node.end_byte()) {
        let trimmed = slice.trim();
        if trimmed.starts_with('`') && trimmed.ends_with('`') && trimmed.len() >= 2 {
            let clean = trimmed.trim_matches('`');
            if !clean.is_empty() && candidates.remove(clean) {
                used.insert(clean);
            }
        }
    }
}

fn walk_ast_for_analysis<'a>(
    root: Node<'_>,
    source: &'a str,
    check_semis: bool,
    candidates: &mut AHashSet<SmolStr>,
    used: &mut AHashSet<&'a str>,
    redundant_semis: &mut AHashSet<usize>,
) {
    let ids = &*ANALYSIS_KIND_IDS;
    let bytes = source.as_bytes();
    let mut cursor = root.walk();

    loop {
        let node = cursor.node();
        let kind_id = node.kind_id();
        let mut skip_children = false;

        if check_semis && kind_id == ids.semicolon && !node.is_named() {
            if crate::rules::semicolons::is_redundant_semicolon(node) {
                redundant_semis.insert(node.start_byte());
            }
            skip_children = true;
        } else if !candidates.is_empty() {
            if kind_id == ids.package_header
                || kind_id == ids.import_list
                || kind_id == ids.import_header
            {
                if check_semis {
                    collect_semis_in_subtree(node, ids.semicolon, redundant_semis);
                }
                skip_children = true;
            } else if kind_id == ids.simple_identifier
                || kind_id == ids.type_identifier
                || kind_id == ids.identifier
            {
                try_record_candidate_identifier(node, source, candidates, used);
                if candidates.is_empty() && !check_semis {
                    return;
                }
                skip_children = true;
            }
        }

        if !skip_children && cursor.goto_first_child() {
            continue;
        }

        if !skip_children && !candidates.is_empty() {
            try_record_backtick_identifier(node, source, bytes, candidates, used);
            if candidates.is_empty() && !check_semis {
                return;
            }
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
