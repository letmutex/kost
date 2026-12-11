use smol_str::SmolStr;
use tree_sitter::Node;

use crate::inference::model::PrimitiveType;
use crate::inference::types::{KotlinType, TypeArg, ast_node_to_kotlin_type};
use crate::syntax::hierarchy::resolve_extension_container;
use crate::syntax::symbol_item::{FileSymbols, ImportItem, find_identifier_node};

pub(crate) fn collect_decl_type_param_names<'a>(
    decl_node: &Node<'a>,
    source: &'a str,
) -> Vec<&'a str> {
    let mut names = Vec::new();
    let mut cursor = decl_node.walk();
    for child in decl_node.children(&mut cursor) {
        if child.kind() == "type_parameters" {
            let mut param_cursor = child.walk();
            for param_node in child.children(&mut param_cursor) {
                if param_node.kind() == "type_parameter"
                    && let Some(id_node) = find_identifier_node(&param_node)
                    && let Some(text) = source
                        .get(id_node.start_byte()..id_node.end_byte())
                        .map(str::trim)
                {
                    names.push(text);
                }
            }
            break;
        }
    }
    names
}

fn find_sibling_nested_type_path(
    decl_node: &Node<'_>,
    source: &str,
    container: Option<&str>,
    name: &str,
    file_symbols: &FileSymbols,
) -> Option<String> {
    let container_path = container?;
    let mut current_parent = decl_node.parent();
    let mut current_container = Some(container_path);

    while let (Some(parent_node), Some(prefix)) = (current_parent, current_container) {
        if parent_node.kind() == "class_body" {
            let mut body_cursor = parent_node.walk();
            for sibling in parent_node.children(&mut body_cursor) {
                if matches!(
                    sibling.kind(),
                    "class_declaration" | "object_declaration" | "companion_object"
                ) && let Some(id_node) = find_identifier_node(&sibling)
                    && source
                        .get(id_node.start_byte()..id_node.end_byte())
                        .map(str::trim)
                        == Some(name)
                {
                    return Some(common::concat_str!(prefix, ".", name));
                }
            }
            current_container = prefix.rsplit_once('.').map(|(outer, _)| outer);
        }
        current_parent = parent_node.parent();
    }

    let mut prefix_opt = Some(container_path);
    while let Some(prefix) = prefix_opt {
        if file_symbols
            .declarations
            .iter()
            .any(|decl| decl.name == name && decl.container_name.as_deref() == Some(prefix))
        {
            return Some(common::concat_str!(prefix, ".", name));
        }
        prefix_opt = prefix.rsplit_once('.').map(|(outer, _)| outer);
    }
    None
}

struct FileQualifyContext<'a> {
    decl_node: &'a Node<'a>,
    source: &'a str,
    container: Option<&'a str>,
    imports: &'a [ImportItem],
    package_name: Option<&'a str>,
    has_star_import: bool,
    file_symbols: &'a FileSymbols,
    type_params: &'a [&'a str],
}

fn qualify_class_path(path: &str, ctx: &FileQualifyContext<'_>) -> String {
    let clean = path.trim();
    if clean.is_empty()
        || ctx.type_params.contains(&clean)
        || PrimitiveType::from_name(clean).is_some()
    {
        return clean.to_string();
    }
    if let Some((head, rest)) = clean.split_once('.') {
        if head.chars().next().is_some_and(char::is_lowercase) {
            return clean.to_string();
        }
        let qualified_head = qualify_class_path(head, ctx);
        return common::concat_str!(qualified_head, ".", rest);
    }
    if let Some(sibling_path) = find_sibling_nested_type_path(
        ctx.decl_node,
        ctx.source,
        ctx.container,
        clean,
        ctx.file_symbols,
    ) {
        return match ctx.package_name {
            Some(pkg) => common::concat_str!(pkg, ".", sibling_path),
            None => sibling_path,
        };
    }
    let declared_locally = ctx
        .file_symbols
        .declarations
        .iter()
        .any(|decl| decl.name == clean && decl.container_name.is_none());
    let package_opt = if !ctx.has_star_import || declared_locally {
        ctx.package_name
    } else {
        None
    };
    resolve_extension_container(clean, ctx.imports, package_opt)
}

fn qualify_kotlin_type(ty: &KotlinType, ctx: &FileQualifyContext<'_>) -> KotlinType {
    match ty {
        KotlinType::Class { name, args } => {
            let qualified_name = qualify_class_path(name.as_str(), ctx);
            let qualified_args = args
                .iter()
                .map(|arg| TypeArg {
                    variance: arg.variance,
                    type_ref: qualify_kotlin_type(&arg.type_ref, ctx),
                })
                .collect();
            KotlinType::Class {
                name: SmolStr::new(qualified_name),
                args: qualified_args,
            }
        }
        KotlinType::Function {
            receiver,
            params,
            return_type,
            is_suspend,
        } => KotlinType::Function {
            receiver: receiver
                .as_ref()
                .map(|rec| Box::new(qualify_kotlin_type(rec, ctx))),
            params: params
                .iter()
                .map(|param| qualify_kotlin_type(param, ctx))
                .collect(),
            return_type: Box::new(qualify_kotlin_type(return_type, ctx)),
            is_suspend: *is_suspend,
        },
        KotlinType::Nullable(inner) => qualify_kotlin_type(inner, ctx).make_nullable(),
        KotlinType::Intersection(types) => KotlinType::Intersection(
            types
                .iter()
                .map(|inner| qualify_kotlin_type(inner, ctx))
                .collect(),
        ),
        KotlinType::Primitive(_)
        | KotlinType::TypeParam(_)
        | KotlinType::Nothing
        | KotlinType::DynamicOrAny => ty.clone(),
    }
}

fn find_specifier_type_node<'a>(spec: &Node<'a>) -> Option<Node<'a>> {
    let mut cursor = spec.walk();
    for child in spec.children(&mut cursor) {
        let kind = child.kind();
        if kind == "constructor_invocation" || kind == "explicit_delegation" {
            let mut inner_cursor = child.walk();
            for inner_child in child.children(&mut inner_cursor) {
                if matches!(inner_child.kind(), "user_type" | "function_type") {
                    return Some(inner_child);
                }
            }
        } else if matches!(kind, "user_type" | "function_type") {
            return Some(child);
        }
    }
    None
}

pub(crate) fn extract_qualified_supertypes(
    decl_node: &Node<'_>,
    source: &str,
    container: Option<&str>,
    full_local_name: &str,
    package_name: &str,
    file_symbols: &FileSymbols,
) -> Vec<String> {
    let type_params = collect_decl_type_param_names(decl_node, source);
    let has_star_import = file_symbols.imports.iter().any(|import| import.is_star);
    let ctx = FileQualifyContext {
        decl_node,
        source,
        container,
        imports: &file_symbols.imports,
        package_name: Some(package_name),
        has_star_import,
        file_symbols,
        type_params: &type_params,
    };
    let class_name = find_identifier_node(decl_node)
        .and_then(|id_node| source.get(id_node.start_byte()..id_node.end_byte()))
        .map(str::trim);

    let mut qualified_supertypes = Vec::new();
    let mut push_spec = |spec: &Node<'_>| {
        let Some(type_node) = find_specifier_type_node(spec) else {
            return;
        };
        let Some(parsed) = ast_node_to_kotlin_type(&type_node, source, &type_params, false) else {
            return;
        };
        let base_name = parsed.base_name();
        let is_self = base_name == full_local_name
            || (!base_name.contains('.') && class_name == Some(base_name));
        if !is_self {
            qualified_supertypes.push(qualify_kotlin_type(&parsed, &ctx).to_string());
        }
    };

    let mut cursor = decl_node.walk();
    for child in decl_node.children(&mut cursor) {
        let kind = child.kind();
        if kind == "delegation_specifiers" {
            let mut inner = child.walk();
            for spec in child.children(&mut inner) {
                push_spec(&spec);
            }
        } else if kind == "delegation_specifier" {
            push_spec(&child);
        }
    }
    qualified_supertypes
}
