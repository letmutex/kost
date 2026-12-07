use std::sync::LazyLock;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum LowerKind {
    Fallback,
    LeafText,
    Semicolon,
    LineComment,
    BlockComment,
    Spine,
    SpineOrPostfix,
    SourceFile,
    PackageHeader,
    ImportList,
    DelimitedList,
    Parenthesized,
    TransparentWrapper,
    ClassDeclaration,
    ClassBody,
    EnumEntry,
    FunctionDeclaration,
    Accessor,
    PropertyDeclaration,
    VariableDeclaration,
    Parameter,
    MultiVariableDeclaration,
    DestructuringDeclaration,
    BackingField,
    PrimaryConstructor,
    SecondaryConstructor,
    ConstructorDelegationCall,
    AnonymousInitializer,
    TypeAlias,
    TypeParameter,
    DelegationSpecifier,
    Modifiers,
    FileAnnotation,
    Annotation,
    ContextReceiver,
    Assignment,
    TypeConstraints,
    UserType,
    SimpleUserType,
    TypeProjection,
    NullableType,
    FunctionType,
    NotNullableType,
    LambdaLiteral,
    AnnotatedLambda,
    LambdaParameters,
    IfExpression,
    WhenExpression,
    WhenEntry,
    WhenSubject,
    GuardCondition,
    TryExpression,
    CatchBlock,
    FinallyBlock,
    ForStatement,
    WhileStatement,
    DoWhileStatement,
    JumpExpression,
    BinaryExpression,
    PrefixExpression,
    AsOrCheckExpression,
    CallableReference,
    ValueArgument,
    StringLiteral,
    TypeOrRangeTest,
    BlockNode,
}

fn classify_decl_kind(kind: &str) -> Option<LowerKind> {
    let resolved = match kind {
        "class_declaration"
        | "interface_declaration"
        | "companion_object"
        | "object_declaration"
        | "object_literal" => LowerKind::ClassDeclaration,
        "class_body" | "enum_class_body" => LowerKind::ClassBody,
        "enum_entry" => LowerKind::EnumEntry,
        "function_declaration" | "anonymous_function" => LowerKind::FunctionDeclaration,
        "getter" | "setter" => LowerKind::Accessor,
        "property_declaration" => LowerKind::PropertyDeclaration,
        "variable_declaration" => LowerKind::VariableDeclaration,
        "parameter" | "class_parameter" | "parameter_with_optional_type" => LowerKind::Parameter,
        "multi_variable_declaration" => LowerKind::MultiVariableDeclaration,
        "destructuring_declaration" => LowerKind::DestructuringDeclaration,
        "backing_field" => LowerKind::BackingField,
        "primary_constructor" => LowerKind::PrimaryConstructor,
        "secondary_constructor" => LowerKind::SecondaryConstructor,
        "constructor_delegation_call" => LowerKind::ConstructorDelegationCall,
        "anonymous_initializer" => LowerKind::AnonymousInitializer,
        "type_alias" | "typealias" => LowerKind::TypeAlias,
        "type_parameter" | "type_constraint" => LowerKind::TypeParameter,
        "delegation_specifier" | "explicit_delegation" => LowerKind::DelegationSpecifier,
        "modifiers"
        | "type_modifiers"
        | "parameter_modifiers"
        | "type_parameter_modifiers"
        | "type_projection_modifiers" => LowerKind::Modifiers,
        "file_annotation" => LowerKind::FileAnnotation,
        "annotation" => LowerKind::Annotation,
        "context_receiver" | "context_parameters" => LowerKind::ContextReceiver,
        _ => return None,
    };
    Some(resolved)
}

fn classify_expr_kind(kind: &str) -> Option<LowerKind> {
    let resolved = match kind {
        "assignment" => LowerKind::Assignment,
        "type_constraints" => LowerKind::TypeConstraints,
        "user_type" => LowerKind::UserType,
        "_simple_user_type" => LowerKind::SimpleUserType,
        "type_projection" => LowerKind::TypeProjection,
        "nullable_type" => LowerKind::NullableType,
        "function_type" => LowerKind::FunctionType,
        "not_nullable_type" => LowerKind::NotNullableType,
        "lambda_literal" => LowerKind::LambdaLiteral,
        "annotated_lambda" => LowerKind::AnnotatedLambda,
        "lambda_parameters" => LowerKind::LambdaParameters,
        "if_expression" => LowerKind::IfExpression,
        "when_expression" => LowerKind::WhenExpression,
        "when_entry" => LowerKind::WhenEntry,
        "when_subject" => LowerKind::WhenSubject,
        "guard_condition" => LowerKind::GuardCondition,
        "try_expression" => LowerKind::TryExpression,
        "catch_block" => LowerKind::CatchBlock,
        "finally_block" => LowerKind::FinallyBlock,
        "for_statement" => LowerKind::ForStatement,
        "while_statement" => LowerKind::WhileStatement,
        "do_while_statement" => LowerKind::DoWhileStatement,
        "jump_expression" => LowerKind::JumpExpression,
        "binary_expression"
        | "elvis_expression"
        | "infix_expression"
        | "range_expression"
        | "additive_expression"
        | "multiplicative_expression"
        | "comparison_expression"
        | "equality_expression"
        | "conjunction_expression"
        | "disjunction_expression" => LowerKind::BinaryExpression,
        "prefix_expression" | "annotated_expression" => LowerKind::PrefixExpression,
        "as_expression" | "check_expression" => LowerKind::AsOrCheckExpression,
        "callable_reference" => LowerKind::CallableReference,
        "value_argument" => LowerKind::ValueArgument,
        "string_literal" | "multiline_string_literal" => LowerKind::StringLiteral,
        "type_test" | "range_test" => LowerKind::TypeOrRangeTest,
        "shebang_line" | "character_literal" => LowerKind::LeafText,
        "block" | "function_body" | "statements" | "control_structure_body" => LowerKind::BlockNode,
        _ => return None,
    };
    Some(resolved)
}

fn classify_lower_kind(kind: &str) -> LowerKind {
    match kind {
        ";" => LowerKind::Semicolon,
        "line_comment" => LowerKind::LineComment,
        "comment" | "multiline_comment" => LowerKind::BlockComment,
        "call_expression" | "navigation_expression" | "indexing_expression" => LowerKind::Spine,
        "postfix_expression" => LowerKind::SpineOrPostfix,
        "source_file" => LowerKind::SourceFile,
        "package_header" => LowerKind::PackageHeader,
        "import_list" => LowerKind::ImportList,
        "function_value_parameters"
        | "function_type_parameters"
        | "class_parameters"
        | "value_arguments"
        | "indexing_suffix"
        | "collection_literal"
        | "type_parameters"
        | "type_arguments" => LowerKind::DelimitedList,
        "parenthesized_expression" | "parenthesized_type" | "parenthesized_user_type" => {
            LowerKind::Parenthesized
        }
        "constructor_invocation"
        | "unescaped_annotation"
        | "when_condition"
        | "directly_assignable_expression"
        | "delegation_specifiers"
        | "interpolated_expression"
        | "spread_expression" => LowerKind::TransparentWrapper,
        _ => classify_decl_kind(kind)
            .or_else(|| classify_expr_kind(kind))
            .unwrap_or(LowerKind::Fallback),
    }
}

static LOWER_DISPATCH: LazyLock<Vec<LowerKind>> = LazyLock::new(|| {
    let language = crate::engine::kotlin_language();
    let count = language.node_kind_count();
    let mut table = Vec::with_capacity(count);
    for id in 0..count as u16 {
        let kind = language.node_kind_for_id(id).unwrap_or("");
        table.push(classify_lower_kind(kind));
    }
    table
});

#[inline]
pub(crate) fn lookup_lower_kind(kind_id: u16) -> LowerKind {
    LOWER_DISPATCH
        .get(kind_id as usize)
        .copied()
        .unwrap_or(LowerKind::Fallback)
}
