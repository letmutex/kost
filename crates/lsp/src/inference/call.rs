use super::context::InferenceContext;
use super::signature::SignatureInfo;
use super::solver::ConstraintSystem;
use super::types::KotlinType;
use crate::indexer::WorkspaceIndex;

use super::call_parser::CallInfo;

/// Unify multiple concrete types to their least common supertype (or Any if heterogeneous)
pub fn unify_types(index: &WorkspaceIndex, types: &[KotlinType]) -> Option<KotlinType> {
    if types.is_empty() {
        return None;
    }
    let mut current = types[0].clone();
    for t in &types[1..] {
        current = super::unify::unify_two_types(index, &current, t)?;
    }
    Some(current)
}

/// Solve generic return type for a standard function call (explicit type args or inferred from value args)
pub fn solve_call_generic_return_type(
    ctx: InferenceContext<'_, '_, '_>,
    sig: &str,
    decl_ret_type: &str,
    receiver_type_str: Option<&str>,
    call_info: &CallInfo,
) -> KotlinType {
    solve_call_generic_return_type_traced(
        ctx,
        sig,
        decl_ret_type,
        receiver_type_str,
        call_info,
        None,
    )
}

/// Solve generic return type for a candidate declaration using pre-parsed SignatureInfo
pub fn solve_call_decl_return_type_traced(
    ctx: InferenceContext<'_, '_, '_>,
    decl: &crate::indexer::DeclarationItem,
    ret_type: Option<&KotlinType>,
    receiver_type_str: Option<&str>,
    call_info: &CallInfo,
    inferred_arg_types: Option<&[Option<KotlinType>]>,
) -> KotlinType {
    let sig_info = SignatureInfo::from_decl(decl);
    solve_call_decl_info_return_type_traced(
        ctx,
        decl,
        sig_info.as_ref(),
        ret_type,
        receiver_type_str,
        call_info,
        inferred_arg_types,
    )
}

/// Solve generic return type using an already-parsed SignatureInfo on stack
pub fn solve_call_decl_info_return_type_traced(
    ctx: InferenceContext<'_, '_, '_>,
    decl: &crate::indexer::DeclarationItem,
    sig_info: Option<&SignatureInfo>,
    ret_type: Option<&KotlinType>,
    receiver_type_str: Option<&str>,
    call_info: &CallInfo,
    inferred_arg_types: Option<&[Option<KotlinType>]>,
) -> KotlinType {
    let sig = decl.signature.as_deref().unwrap_or("");
    solve_call_generic_return_type_impl(
        ctx,
        sig,
        sig_info,
        CallReturn::Typed(ret_type),
        receiver_type_str,
        call_info,
        inferred_arg_types,
    )
}

/// Solve generic return type with active trace logging
pub fn solve_call_generic_return_type_traced(
    ctx: InferenceContext<'_, '_, '_>,
    sig: &str,
    decl_ret_type: &str,
    receiver_type_str: Option<&str>,
    call_info: &CallInfo,
    inferred_arg_types: Option<&[Option<KotlinType>]>,
) -> KotlinType {
    let sig_info = SignatureInfo::parse(sig);
    solve_call_generic_return_type_impl(
        ctx,
        sig,
        sig_info.as_ref(),
        CallReturn::Raw(decl_ret_type),
        receiver_type_str,
        call_info,
        inferred_arg_types,
    )
}

enum CallReturn<'a> {
    Typed(Option<&'a KotlinType>),
    Raw(&'a str),
}

fn resolve_target_return_type(
    system: &ConstraintSystem,
    sig_info: Option<&SignatureInfo>,
    return_type: CallReturn<'_>,
) -> KotlinType {
    let (explicit_ret_type, fallback_ret_type_str) = match return_type {
        CallReturn::Typed(ty) => (ty, None),
        CallReturn::Raw(name) => (None, Some(name)),
    };
    explicit_ret_type
        .cloned()
        .or_else(|| sig_info.and_then(|info| info.return_type.clone()))
        .or_else(|| fallback_ret_type_str.and_then(|s| system.parse_with_params(s)))
        .or_else(|| fallback_ret_type_str.and_then(super::types::parse_type_signature))
        .unwrap_or_else(|| {
            fallback_ret_type_str
                .map(KotlinType::simple_class)
                .unwrap_or(KotlinType::UNIT)
        })
}

fn try_recover_erased_getter(
    index: &WorkspaceIndex,
    callee: &str,
    substituted: &KotlinType,
    receiver_type_str: Option<&str>,
) -> Option<KotlinType> {
    if substituted.is_any() && (callee == "getValue" || callee == "value") {
        let rec_str = receiver_type_str?;
        let arg = super::generics::recover_erased_generic_arg(index, rec_str)?;
        super::types::parse_type_signature(&arg)
    } else {
        None
    }
}

fn solve_call_generic_return_type_impl(
    mut ctx: InferenceContext<'_, '_, '_>,
    sig: &str,
    sig_info: Option<&SignatureInfo>,
    return_type: CallReturn<'_>,
    receiver_type_str: Option<&str>,
    call_info: &CallInfo,
    inferred_arg_types: Option<&[Option<KotlinType>]>,
) -> KotlinType {
    let has_trace = ctx.tracer.is_active();
    if has_trace {
        ctx.tracer.enter_scope("GenericCall", call_info.callee);
    }

    let mut system = if let Some(info) = sig_info {
        ConstraintSystem::from_signature_info(ctx.index, info)
    } else {
        ConstraintSystem::from_signature(ctx.index, sig)
    };

    populate_receiver_and_explicit_type_args(
        &mut system,
        ctx.index,
        ctx.current_url,
        sig,
        receiver_type_str,
        &call_info.explicit_type_args,
    );

    populate_value_arg_constraints(
        &mut system,
        ctx.reborrow(),
        sig,
        sig_info,
        &call_info.value_args,
        inferred_arg_types,
    );

    let target = resolve_target_return_type(&system, sig_info, return_type);
    let substituted = system.solve_and_substitute(&target);

    if let Some(recovered) =
        try_recover_erased_getter(ctx.index, call_info.callee, &substituted, receiver_type_str)
    {
        if has_trace {
            ctx.tracer.exit_scope(Some(&recovered.to_string()));
        }
        return recovered;
    }

    if has_trace {
        for (param, bound) in &system.bindings {
            ctx.tracer
                .record_binding(param.as_str(), &bound.to_string());
        }
        ctx.tracer.exit_scope(Some(&substituted.to_string()));
    }
    substituted
}

fn populate_receiver_and_explicit_type_args(
    system: &mut ConstraintSystem,
    index: &WorkspaceIndex,
    current_url: &tower_lsp::lsp_types::Url,
    sig: &str,
    receiver_type_str: Option<&str>,
    explicit_type_args: &[String],
) {
    if let Some(rec_str) = receiver_type_str {
        system.add_container_type_params(rec_str);
        system.add_receiver_constraint(sig, rec_str);
    }

    for (param, explicit_arg) in system
        .type_params
        .clone()
        .iter()
        .zip(explicit_type_args.iter())
    {
        let clean_arg = explicit_arg.trim();
        if !clean_arg.is_empty()
            && let Some(k_ty) = super::types::parse_type_signature(clean_arg)
        {
            let qualified = super::qualification::qualify_type(index, current_url, &k_ty);
            system.bind(param.clone(), qualified);
        }
    }
}

fn populate_value_arg_constraints(
    system: &mut ConstraintSystem,
    mut ctx: InferenceContext<'_, '_, '_>,
    sig: &str,
    sig_info: Option<&SignatureInfo>,
    value_args: &[&str],
    inferred_arg_types: Option<&[Option<KotlinType>]>,
) {
    let parsed_args: Vec<_> = value_args
        .iter()
        .map(|arg| crate::syntax::ast_call_view::parse_call_arg(arg))
        .collect();
    let mapped_params =
        sig_info.map(|info| super::overload::map_call_args_to_params(&info.params, &parsed_args));

    for (idx, parsed_arg) in parsed_args.iter().enumerate() {
        let expected_param = if let Some(ref mapped) = mapped_params {
            mapped
                .get(idx)
                .and_then(|p| *p)
                .and_then(|p| system.parse_with_params(&p.type_name))
        } else if let Some(param_str) = crate::signature::extract_param_type_by_index(sig, idx) {
            system.parse_with_params(&param_str)
        } else {
            None
        };

        let substituted_expected = expected_param
            .as_ref()
            .map(|ty| ty.substitute(&system.bindings));
        let arg_type = inferred_arg_types
            .and_then(|args| args.get(idx))
            .and_then(|opt| opt.as_ref())
            .cloned()
            .or_else(|| {
                super::expression::infer_receiver_type_expected_traced(
                    ctx.sub(),
                    &parsed_arg.expr,
                    substituted_expected.as_ref(),
                )
            });

        if let Some(arg_type) = arg_type
            && let Some(expected) = expected_param
        {
            system.add_subtype_constraint(&arg_type, &expected);
        }
    }
}
