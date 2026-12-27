use tower_lsp::lsp_types::DocumentSymbol;
use tree_sitter::Node;

use crate::parser::extract_signature;
use crate::position::node_to_utf16_range;
use crate::syntax::symbol_item::{find_identifier_node, map_declaration_item_info};
use crate::syntax::symbols::check_infix_class_or_interface;

/// Recursively extract document symbols for LSP outline
pub fn extract_document_symbols(node: Node, source: &str) -> Vec<DocumentSymbol> {
    let mut symbols = Vec::new();
    let mut cursor = node.walk();

    for child in node.children(&mut cursor) {
        if let Some((name, kind, id_node, body_node)) =
            check_infix_class_or_interface(&child, source)
        {
            let children = extract_document_symbols(body_node, source);
            #[allow(deprecated)]
            symbols.push(DocumentSymbol {
                name: name.to_string(),
                detail: extract_signature(&child, source),
                kind,
                tags: None,
                deprecated: None,
                range: node_to_utf16_range(child, source),
                selection_range: node_to_utf16_range(id_node, source),
                children: (!children.is_empty()).then_some(children),
            });
            continue;
        }

        let Some((name, kind, _)) = map_declaration_item_info(child, source, None) else {
            let nested = extract_document_symbols(child, source);
            symbols.extend(nested);
            continue;
        };

        let children = extract_document_symbols(child, source);
        let range = node_to_utf16_range(child, source);
        let id_range = find_identifier_node(&child)
            .map(|identifier| node_to_utf16_range(identifier, source))
            .unwrap_or(range);
        #[allow(deprecated)]
        symbols.push(DocumentSymbol {
            name: name.to_string(),
            detail: extract_signature(&child, source),
            kind,
            tags: None,
            deprecated: None,
            range,
            selection_range: id_range,
            children: (!children.is_empty()).then_some(children),
        });
    }

    symbols
}

#[cfg(test)]
mod tests {
    use super::extract_document_symbols;
    use crate::parser::parse_source;
    use tower_lsp::lsp_types::{Position, Range};

    #[test]
    fn document_symbol_ranges_use_utf16_columns() {
        let source = "/* 😀 */ val name = \"é\"\n";
        let tree = parse_source(source).unwrap();
        let symbols = extract_document_symbols(tree.root_node(), source);
        let property = &symbols[0];
        assert_eq!(
            property.selection_range,
            Range::new(Position::new(0, 13), Position::new(0, 17))
        );
        assert_eq!(property.range.end, Position::new(0, 23));
    }
}
