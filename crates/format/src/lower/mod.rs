pub mod annotation;
pub mod assignment;
pub mod backing_field;
pub mod binary;
pub mod binary_chain;
pub mod block;
pub mod builders;
pub mod chain;
pub mod chain_call;
pub mod chain_format;
pub mod chain_step;
pub mod class_body;
pub mod constructors;
pub mod context;
pub mod context_receiver;
pub mod control;
pub mod control_utils;
pub mod cst_norm;
pub mod decl;
pub mod destructuring;
mod dispatch;
pub mod func;
pub mod imports;
pub mod lambda;
pub mod lambda_params;
pub mod loops;
pub mod params;
pub mod property;
pub mod source_file;
pub mod strings;
pub mod try_catch;
pub mod types;
pub mod unary;
pub mod when_expr;

use tree_sitter::Node;

use crate::doc::Doc;
use crate::lower::chain::format_chain_spine;
use crate::lower::chain_step::flatten_spine;
pub use crate::lower::context::LowerContext;
use crate::lower::dispatch::{LowerKind, lookup_lower_kind};
use crate::verbatim::lower_verbatim;

#[inline]
fn lower_decl_dispatch<'a>(
    dispatch: LowerKind,
    node: Node<'a>,
    ctx: &LowerContext<'a, '_>,
) -> Option<Doc<'a>> {
    let doc = match dispatch {
        LowerKind::ClassDeclaration => decl::lower_class_declaration(node, ctx, &lower_node),
        LowerKind::ClassBody => class_body::lower_class_body(node, ctx, &lower_node),
        LowerKind::EnumEntry => class_body::lower_enum_entry(node, ctx, &lower_node),
        LowerKind::FunctionDeclaration => func::lower_function_declaration(node, ctx, &lower_node),
        LowerKind::Accessor => func::lower_accessor(node, ctx, &lower_node),
        LowerKind::PropertyDeclaration => {
            property::lower_property_declaration(node, ctx, &lower_node)
        }
        LowerKind::VariableDeclaration => {
            property::lower_variable_declaration(node, ctx, &lower_node)
        }
        LowerKind::Parameter => params::lower_parameter(node, ctx, &lower_node),
        LowerKind::MultiVariableDeclaration => {
            destructuring::lower_multi_variable_declaration(node, ctx, &lower_node)
        }
        LowerKind::DestructuringDeclaration => {
            assignment::lower_destructuring_declaration(node, ctx, &lower_node)
        }
        LowerKind::BackingField => backing_field::lower_backing_field(node, ctx, &lower_node),
        LowerKind::PrimaryConstructor => {
            constructors::lower_primary_constructor(node, ctx, &lower_node)
        }
        LowerKind::SecondaryConstructor => {
            constructors::lower_secondary_constructor(node, ctx, &lower_node)
        }
        LowerKind::ConstructorDelegationCall => {
            constructors::lower_constructor_delegation_call(node, ctx, &lower_node)
        }
        LowerKind::AnonymousInitializer => {
            class_body::lower_anonymous_initializer(node, ctx, &lower_node)
        }
        LowerKind::TypeAlias => types::lower_type_alias(node, ctx, &lower_node),
        LowerKind::TypeParameter => types::lower_type_parameter(node, ctx, &lower_node),
        LowerKind::DelegationSpecifier => types::lower_delegation_specifier(node, ctx, &lower_node),
        LowerKind::Modifiers => annotation::lower_modifiers(node, ctx, &lower_node),
        LowerKind::FileAnnotation => annotation::lower_file_annotation(node, ctx, &lower_node),
        LowerKind::Annotation => annotation::lower_annotation(node, ctx, &lower_node),
        LowerKind::ContextReceiver => {
            context_receiver::lower_context_receiver(node, ctx, &lower_node)
        }
        _ => return None,
    };
    Some(doc)
}

#[inline]
fn lower_expr_dispatch<'a>(
    dispatch: LowerKind,
    node: Node<'a>,
    ctx: &LowerContext<'a, '_>,
) -> Doc<'a> {
    match dispatch {
        LowerKind::Assignment => assignment::lower_assignment(node, ctx, &lower_node),
        LowerKind::TypeConstraints => types::lower_type_constraints(node, ctx, &lower_node),
        LowerKind::UserType => types::lower_user_type(node, ctx, &lower_node),
        LowerKind::SimpleUserType => types::lower_simple_user_type(node, ctx, &lower_node),
        LowerKind::TypeProjection => types::lower_type_projection(node, ctx, &lower_node),
        LowerKind::NullableType => types::lower_nullable_type(node, ctx, &lower_node),
        LowerKind::FunctionType => types::lower_function_type(node, ctx, &lower_node),
        LowerKind::NotNullableType => types::lower_not_nullable_type(node, ctx, &lower_node),
        LowerKind::LambdaLiteral => lambda::lower_lambda_literal(node, ctx, &lower_node),
        LowerKind::AnnotatedLambda => lambda::lower_annotated_lambda(node, ctx, &lower_node),
        LowerKind::LambdaParameters => {
            lambda_params::lower_lambda_parameters(node, ctx, &lower_node).0
        }
        LowerKind::IfExpression => control::lower_if_expression(node, ctx, &lower_node),
        LowerKind::WhenExpression => when_expr::lower_when_expression(node, ctx, &lower_node),
        LowerKind::WhenEntry => when_expr::lower_when_entry(node, ctx, &lower_node),
        LowerKind::WhenSubject => when_expr::lower_when_subject(node, ctx, &lower_node),
        LowerKind::GuardCondition => when_expr::lower_guard_condition(node, ctx, &lower_node),
        LowerKind::TryExpression => try_catch::lower_try_expression(node, ctx, &lower_node),
        LowerKind::CatchBlock => try_catch::lower_catch_block(node, ctx, &lower_node),
        LowerKind::FinallyBlock => try_catch::lower_finally_block(node, ctx, &lower_node),
        LowerKind::ForStatement => loops::lower_for_statement(node, ctx, &lower_node),
        LowerKind::WhileStatement => loops::lower_while_statement(node, ctx, &lower_node),
        LowerKind::DoWhileStatement => loops::lower_do_while_statement(node, ctx, &lower_node),
        LowerKind::JumpExpression => control_utils::lower_jump_expression(node, ctx, &lower_node),
        LowerKind::BinaryExpression => binary::lower_binary_expression(node, ctx, &lower_node),
        LowerKind::PrefixExpression => unary::lower_prefix_expression(node, ctx, &lower_node),
        LowerKind::AsOrCheckExpression => {
            binary::lower_as_or_check_expression(node, ctx, &lower_node)
        }
        LowerKind::CallableReference => types::lower_callable_reference(node, ctx, &lower_node),
        LowerKind::ValueArgument => params::lower_value_argument(node, ctx, &lower_node),
        LowerKind::StringLiteral => strings::lower_string_literal(node, ctx),
        LowerKind::TypeOrRangeTest => {
            control_utils::lower_type_or_range_test(node, ctx, &lower_node)
        }
        LowerKind::BlockNode => block::lower_block_node(node, ctx, &lower_node),
        _ => lower_verbatim(node, ctx.source),
    }
}

pub fn lower_node<'a>(node: Node<'a>, ctx: &LowerContext<'a, '_>) -> Doc<'a> {
    let dispatch = lookup_lower_kind(node.kind_id());
    match dispatch {
        LowerKind::Fallback => {
            if node.child_count() == 0 {
                Doc::text(ctx.node_text(&node))
            } else {
                lower_verbatim(node, ctx.source)
            }
        }
        LowerKind::LeafText => Doc::text(ctx.node_text(&node)),
        LowerKind::Semicolon => {
            if ctx.is_redundant_semicolon(&node) {
                Doc::empty()
            } else {
                Doc::text(";")
            }
        }
        LowerKind::LineComment => Doc::line_comment(ctx.node_text(&node), false, false),
        LowerKind::BlockComment => {
            let text = ctx.node_text(&node);
            if text.starts_with("/**") {
                crate::rules::kdoc::format_kdoc(text, ctx.options.max_width)
            } else {
                Doc::text(text)
            }
        }
        LowerKind::Spine => {
            let (receiver, segments) = flatten_spine(node, ctx);
            if receiver.id() != node.id() || !segments.is_empty() {
                format_chain_spine(receiver, segments, ctx, &lower_node)
            } else if node.child_count() == 0 {
                Doc::text(ctx.node_text(&node))
            } else {
                lower_verbatim(node, ctx.source)
            }
        }
        LowerKind::SpineOrPostfix => {
            let (receiver, segments) = flatten_spine(node, ctx);
            if receiver.id() != node.id() || !segments.is_empty() {
                format_chain_spine(receiver, segments, ctx, &lower_node)
            } else {
                unary::lower_postfix_expression(node, ctx, &lower_node)
            }
        }
        LowerKind::SourceFile => source_file::lower_source_file(node, ctx, &lower_node),
        LowerKind::PackageHeader => imports::lower_package_header(node, ctx, &lower_node),
        LowerKind::ImportList => imports::lower_import_list(node, ctx, &lower_node),
        LowerKind::DelimitedList => params::lower_delimited_list_node(node, ctx, &lower_node),
        LowerKind::Parenthesized => lower_parenthesized(node, ctx),
        LowerKind::TransparentWrapper => lower_transparent_wrapper(node, ctx),
        _ => lower_decl_dispatch(dispatch, node, ctx)
            .unwrap_or_else(|| lower_expr_dispatch(dispatch, node, ctx)),
    }
}

fn lower_transparent_wrapper<'a>(node: Node<'a>, ctx: &LowerContext<'a, '_>) -> Doc<'a> {
    let count = node.child_count();
    if count == 1
        && let Some(only_child) = node.child(0)
    {
        return lower_node(only_child, ctx);
    }
    let mut docs = Vec::with_capacity(count);
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        docs.push(lower_node(child, ctx));
    }
    Doc::concat(docs)
}

fn lower_parenthesized<'a>(node: Node<'a>, ctx: &LowerContext<'a, '_>) -> Doc<'a> {
    let mut docs = Vec::with_capacity(node.child_count());
    docs.push(Doc::text("("));
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let kind = crate::engine::node_kind(child);
        if kind != "(" && kind != ")" {
            docs.push(lower_node(child, ctx));
        }
    }
    docs.push(Doc::text(")"));
    Doc::concat(docs)
}
