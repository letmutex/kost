use ahash::AHashSet;
use smol_str::SmolStr;
use tower_lsp::lsp_types::{Position, Url};
use tree_sitter::Node;

use super::ast_eval::{AstEvalContext, infer_expression_node};
use super::context::InferenceContext;
use super::expression::infer_receiver_type_depth;
use super::qualification::{qualify_type, resolve_full_type_name};
use super::scope_lambda::resolve_enclosing_lambda_type;
use super::trace::Tracer;
use super::types::KotlinType;
use crate::indexer::{DeclarationItem, WorkspaceIndex};
use crate::parser::{
    extract_identifier_text, find_enclosing_declaration_node, find_node_at_position, parse_source,
};
use crate::syntax::ast_extra::extract_single_expression_body;
use crate::syntax::ast_util::extract_initializer_node;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeReceiverKind {
    ClassBody,
    ExtensionFunction,
    LambdaReceiver,
}

#[derive(Debug, Clone)]
pub struct ScopeReceiver {
    pub type_ref: KotlinType,
    pub kind: ScopeReceiverKind,
    pub label: Option<SmolStr>,
    pub node_start_byte: usize,
}

pub struct ScopeContext<'a> {
    pub index: &'a WorkspaceIndex,
    pub current_url: &'a Url,
    pub receivers: Vec<ScopeReceiver>,
}

impl<'a> ScopeContext<'a> {
    pub fn new(index: &'a WorkspaceIndex, current_url: &'a Url) -> Self {
        Self {
            index,
            current_url,
            receivers: Vec::new(),
        }
    }

    pub fn push_receiver(
        &mut self,
        type_ref: KotlinType,
        kind: ScopeReceiverKind,
        label: Option<SmolStr>,
        node_start_byte: usize,
    ) {
        self.receivers.push(ScopeReceiver {
            type_ref,
            kind,
            label,
            node_start_byte,
        });
    }

    pub fn current_this(&self) -> Option<&KotlinType> {
        self.receivers.first().map(|r| &r.type_ref)
    }

    pub fn find_this_by_label(&self, label: &str) -> Option<&KotlinType> {
        self.receivers
            .iter()
            .find(|r| r.label.as_deref() == Some(label))
            .map(|r| &r.type_ref)
    }

    pub fn collect_visible_container_names(&self) -> AHashSet<String> {
        let mut names = AHashSet::default();
        for receiver in &self.receivers {
            let base = receiver.type_ref.base_name();
            let short = base.rsplit('.').next().unwrap_or(base);
            names.insert(base.to_string());
            names.insert(short.to_string());
            for sup in self.index.get_all_supertypes(base) {
                let sup_bare = sup.split('<').next().unwrap_or(&sup).trim();
                let sup_short = sup_bare.rsplit('.').next().unwrap_or(sup_bare);
                names.insert(sup.clone());
                names.insert(sup_bare.to_string());
                names.insert(sup_short.to_string());
            }
        }
        names
    }
}

fn resolve_qualified_scope_type(
    index: &WorkspaceIndex,
    current_url: &Url,
    type_name: &str,
) -> Option<KotlinType> {
    let full = resolve_full_type_name(index, current_url, type_name);
    let parsed = super::types::parse_type_signature(&full)?;
    Some(qualify_type(index, current_url, &parsed))
}

fn enclosing_receiver(
    index: &WorkspaceIndex,
    current_url: &Url,
    node: Node,
    pos: Position,
    source: &str,
    root: Node,
    depth: usize,
) -> Option<ScopeReceiver> {
    let (type_ref, kind, label) = match node.kind() {
        "lambda_literal" => {
            if node.start_position() >= crate::position::position_to_point(pos) {
                return None;
            }
            let lambda_pos = crate::position::point_to_position(node.start_position());
            let (
                KotlinType::Function {
                    receiver: Some(receiver),
                    ..
                },
                label,
            ) = resolve_enclosing_lambda_type(
                index,
                current_url,
                node,
                lambda_pos,
                source,
                Some(root),
                depth + 1,
            )?
            else {
                return None;
            };
            (*receiver, ScopeReceiverKind::LambdaReceiver, label)
        }
        "function_declaration" => {
            let receiver =
                crate::syntax::ast_util::find_enclosing_extension_receiver(node, source)?;
            let qualified = resolve_qualified_scope_type(index, current_url, &receiver)?;
            let name = extract_identifier_text(&node, source).map(SmolStr::new);
            (qualified, ScopeReceiverKind::ExtensionFunction, name)
        }
        kind @ ("class_declaration" | "object_declaration" | "companion_object") => {
            let name = extract_identifier_text(&node, source)
                .or_else(|| (kind == "companion_object").then_some("Companion"))
                .filter(|name| !name.is_empty())?;
            let qualified = resolve_qualified_scope_type(index, current_url, name)?;
            (
                qualified,
                ScopeReceiverKind::ClassBody,
                Some(SmolStr::new(name)),
            )
        }
        _ => return None,
    };
    Some(ScopeReceiver {
        type_ref,
        kind,
        label,
        node_start_byte: node.start_byte(),
    })
}

/// Walk from the innermost scope outwards. Resolving a lambda may itself
/// need outer receivers, so only evaluate the scopes the caller consumes.
pub(super) fn enclosing_receivers(
    index: &WorkspaceIndex,
    current_url: &Url,
    pos: Position,
    source: &str,
    root: Node,
    depth: usize,
) -> impl Iterator<Item = ScopeReceiver> {
    let target = find_node_at_position(root, pos);
    std::iter::successors(target, |node| node.parent()).filter_map(move |node| {
        enclosing_receiver(index, current_url, node, pos, source, root, depth)
    })
}

pub fn build_scope_context<'a>(
    index: &'a WorkspaceIndex,
    current_url: &'a Url,
    pos: Position,
    source: &str,
    root: Node<'a>,
    depth: usize,
) -> ScopeContext<'a> {
    ScopeContext {
        index,
        current_url,
        receivers: enclosing_receivers(index, current_url, pos, source, root, depth).collect(),
    }
}

pub(super) fn implicit_receivers(
    index: &WorkspaceIndex,
    current_url: &Url,
    pos: Position,
    source: &str,
    root: Option<Node>,
    depth: usize,
) -> impl Iterator<Item = KotlinType> {
    root.filter(|_| depth <= super::MAX_INFERENCE_DEPTH)
        .into_iter()
        .flat_map(move |root| enclosing_receivers(index, current_url, pos, source, root, depth))
        .map(|receiver| receiver.type_ref)
}

pub fn collect_implicit_receivers(
    index: &WorkspaceIndex,
    current_url: &Url,
    pos: Position,
    source: &str,
    root: Option<Node>,
    depth: usize,
) -> Vec<KotlinType> {
    implicit_receivers(index, current_url, pos, source, root, depth).collect()
}

pub(crate) fn eval_function_expr_with_scope(
    index: &WorkspaceIndex,
    decl_url: &Url,
    decl_source: &str,
    root_node: Node,
    expr_node: Node,
    depth: usize,
) -> Option<KotlinType> {
    let expr_pos = crate::position::point_to_position(expr_node.start_position());
    let mut tracer = Tracer::Noop;
    let inf_ctx = InferenceContext::new(
        index,
        decl_url,
        expr_pos,
        decl_source,
        Some(root_node),
        depth + 1,
        &mut tracer,
    );
    let mut eval_ctx = AstEvalContext::from_ctx(inf_ctx);
    let scope_ctx = build_scope_context(index, decl_url, expr_pos, decl_source, root_node, depth);
    eval_ctx.scope_stack = scope_ctx
        .receivers
        .into_iter()
        .rev()
        .map(|r| r.type_ref)
        .collect();
    infer_expression_node(&mut eval_ctx, expr_node)
}

pub(crate) fn extract_function_expr_body<'a>(fn_node: &Node<'a>) -> Option<Node<'a>> {
    extract_initializer_node(fn_node).or_else(|| {
        fn_node
            .children(&mut fn_node.walk())
            .find(|c| c.kind() == "function_body")
            .and_then(|body| extract_initializer_node(&body))
    })
}

pub fn infer_single_expression_with_root(
    index: &WorkspaceIndex,
    decl_url: &Url,
    decl: &DeclarationItem,
    decl_source: &str,
    root: Option<Node>,
    depth: usize,
) -> Option<KotlinType> {
    if depth > super::MAX_INFERENCE_DEPTH {
        return None;
    }
    let parsed_tree = root.is_none().then(|| parse_source(decl_source)).flatten();
    let root_node = root.or_else(|| parsed_tree.as_ref().map(|t| t.root_node()))?;
    let id_node = find_node_at_position(root_node, decl.selection_range.start)?;
    let fn_node = find_enclosing_declaration_node(id_node);

    if let Some(expr_node) = extract_function_expr_body(&fn_node)
        && let Some(inferred) =
            eval_function_expr_with_scope(index, decl_url, decl_source, root_node, expr_node, depth)
    {
        return Some(inferred);
    }

    let rhs_expr = extract_single_expression_body(&fn_node, decl_source)?;
    infer_receiver_type_depth(
        index,
        decl_url,
        rhs_expr,
        decl.selection_range.start,
        decl_source,
        Some(root_node),
        depth + 1,
    )
}

/// Infer return type for single-expression functions (`fun foo() = expr`)
pub fn infer_single_expression_function_return_type(
    index: &WorkspaceIndex,
    decl_url: &Url,
    decl: &DeclarationItem,
    decl_source: &str,
    depth: usize,
) -> Option<KotlinType> {
    infer_single_expression_with_root(index, decl_url, decl, decl_source, None, depth)
}
