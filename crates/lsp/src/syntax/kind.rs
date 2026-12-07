use std::sync::LazyLock;
use tree_sitter::Node;

pub(crate) fn kotlin_language() -> tree_sitter::Language {
    unsafe { std::mem::transmute((tree_sitter_kotlin::LANGUAGE.into_raw())()) }
}

static KOTLIN_KIND_NAMES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let language = kotlin_language();
    let count = language.node_kind_count();
    let mut names = Vec::with_capacity(count);
    for id in 0..count as u16 {
        names.push(language.node_kind_for_id(id).unwrap_or(""));
    }
    names
});

/// Fast O(1) lookup of a node's kind string by `kind_id` without C-string `strlen` or UTF-8 validation.
#[inline]
pub fn node_kind(node: Node<'_>) -> &'static str {
    let id = node.kind_id() as usize;
    let names = &*KOTLIN_KIND_NAMES;
    if id < names.len() {
        names[id]
    } else if node.is_error() {
        "ERROR"
    } else {
        node.kind()
    }
}

pub(crate) struct CommonKindIds {
    pub line_comment: u16,
    pub multiline_comment: u16,
    pub package_header: u16,
    pub simple_identifier: u16,
    pub type_identifier: u16,
    pub identifier: u16,
    pub interpolated_identifier: u16,
}

static COMMON_KIND_IDS: LazyLock<CommonKindIds> = LazyLock::new(|| {
    let language = kotlin_language();
    let ids = CommonKindIds {
        line_comment: language.id_for_node_kind("line_comment", true),
        multiline_comment: language.id_for_node_kind("multiline_comment", true),
        package_header: language.id_for_node_kind("package_header", true),
        simple_identifier: language.id_for_node_kind("simple_identifier", true),
        type_identifier: language.id_for_node_kind("type_identifier", true),
        identifier: language.id_for_node_kind("identifier", true),
        interpolated_identifier: language.id_for_node_kind("interpolated_identifier", true),
    };
    debug_assert_ne!(ids.line_comment, 0);
    debug_assert_ne!(ids.multiline_comment, 0);
    debug_assert_ne!(ids.package_header, 0);
    debug_assert_ne!(ids.simple_identifier, 0);
    debug_assert_ne!(ids.type_identifier, 0);
    debug_assert_ne!(ids.identifier, 0);
    debug_assert_ne!(ids.interpolated_identifier, 0);
    ids
});

#[inline]
pub(crate) fn common_kind_ids() -> &'static CommonKindIds {
    &COMMON_KIND_IDS
}
