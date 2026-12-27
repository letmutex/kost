use tower_lsp::lsp_types::Url;

use super::hierarchy::is_in_container_hierarchy;
use crate::indexer::WorkspaceIndex;
use crate::inference::types::{KotlinType, parse_type_signature_with_params};

pub(super) fn is_type_conforming(
    index: &WorkspaceIndex,
    cand_url: &Url,
    arg_type: &KotlinType,
    param_ty: &str,
    type_params: &[&str],
) -> bool {
    let Some(parsed_param) = parse_type_signature_with_params(param_ty, type_params) else {
        let full_arg =
            crate::inference::resolve_full_type_name(index, cand_url, arg_type.base_name());
        return is_in_container_hierarchy(index, &full_arg, param_ty.trim());
    };

    is_kotlin_type_conforming(index, cand_url, arg_type, &parsed_param)
}

pub(super) fn is_kotlin_type_conforming(
    index: &WorkspaceIndex,
    cand_url: &Url,
    arg_type: &KotlinType,
    param_type: &KotlinType,
) -> bool {
    if arg_type.is_nullable() && !param_type.is_nullable() {
        return false;
    }

    match (
        arg_type.unwrap_nullable_ref(),
        param_type.unwrap_nullable_ref(),
    ) {
        (_, KotlinType::TypeParam(_)) => true,
        (
            KotlinType::Function {
                params: actual_params,
                return_type: actual_ret,
                ..
            },
            KotlinType::Function {
                params: param_params,
                return_type: param_ret,
                ..
            },
        ) => {
            function_parameters_conform(index, cand_url, actual_params, param_params)
                && (param_ret.is_unit()
                    || is_kotlin_type_conforming(index, cand_url, actual_ret, param_ret))
        }
        _ => {
            let clean_param = param_type.unwrap_nullable_ref().base_name();
            let full_arg =
                crate::inference::resolve_full_type_name(index, cand_url, arg_type.base_name());
            is_in_container_hierarchy(index, &full_arg, clean_param)
        }
    }
}

/// Unit discards the lambda result. On a parameter mismatch, the caller still
/// needs full inference because another overload may depend on the return type.
pub(super) fn matches_unit_lambda(
    index: &WorkspaceIndex,
    cand_url: &Url,
    argument: tree_sitter::Node,
    source: &str,
    param_ty: &str,
    type_params: &[&str],
) -> bool {
    if argument.kind() != "lambda_literal" {
        return false;
    }
    let Some(expected) = parse_type_signature_with_params(param_ty, type_params) else {
        return false;
    };
    let KotlinType::Function {
        params,
        return_type,
        ..
    } = expected.unwrap_nullable_ref()
    else {
        return false;
    };
    return_type.is_unit()
        && function_parameters_conform(
            index,
            cand_url,
            &crate::inference::lambda_ast::extract_lambda_param_types(argument, source),
            params,
        )
}

fn function_parameters_conform(
    index: &WorkspaceIndex,
    cand_url: &Url,
    actual: &[KotlinType],
    expected: &[KotlinType],
) -> bool {
    if actual.is_empty() {
        // A lambda with no explicit parameters may use an implicit it.
        return expected.len() <= 1;
    }
    actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(arg, param)| {
            arg.is_nullable() == param.is_nullable()
                && (is_kotlin_type_conforming(index, cand_url, param, arg)
                    || is_kotlin_type_conforming(index, cand_url, arg, param))
        })
}

pub(super) fn is_functional_type_name(type_name: &str) -> bool {
    KotlinType::parse(type_name).is_some_and(|kt| kt.is_function())
}
