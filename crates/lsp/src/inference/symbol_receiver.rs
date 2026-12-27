use tower_lsp::lsp_types::Url;

use super::context::InferenceContext;
use super::qualification::{resolve_full_type_name, resolve_type_by_imports_or_package};
use super::trace::Tracer;
use super::types::KotlinType;
use super::variable::resolve_local_receiver_kt_traced;
use crate::indexer::{DeclarationItem, WorkspaceIndex};

pub(crate) fn resolve_companion_object_type(
    index: &WorkspaceIndex,
    current_url: &Url,
    ty: &KotlinType,
) -> Option<KotlinType> {
    let KotlinType::Class { name, args } = ty else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    let bare = name.as_str();
    let short = bare.rsplit('.').next().unwrap_or(bare);
    let candidate = super::member_origin::CandidateContainer {
        lookup_key: bare.to_string(),
        expected_qualified: super::member_origin::is_package_qualified_name(bare)
            .then(|| bare.to_string()),
        is_direct_receiver: true,
    };
    for key in [bare, short] {
        let Some(decls) = index.container_to_decls.get(key) else {
            continue;
        };
        for (decl_url, decl) in decls {
            if super::member_origin::is_companion_object_decl(decl)
                && (!decl.is_private || decl_url.as_ref() == current_url)
                && super::member_origin::matches_container_origin(
                    index,
                    current_url,
                    &candidate,
                    decl_url.as_ref(),
                    decl.as_ref(),
                )
            {
                return Some(KotlinType::simple_class(common::concat_smol_str!(
                    bare,
                    ".",
                    decl.name.as_str()
                )));
            }
        }
        if key == bare && bare == short {
            break;
        }
    }
    None
}

pub fn resolve_named_symbol_receiver(
    ctx: InferenceContext<'_, '_, '_>,
    clean: &str,
) -> Option<KotlinType> {
    resolve_named_symbol_receiver_with_companion(ctx, clean, false)
}

pub(crate) fn resolve_named_symbol_receiver_with_companion(
    ctx: InferenceContext<'_, '_, '_>,
    clean: &str,
    promote_companion: bool,
) -> Option<KotlinType> {
    if let Some(local_type) = resolve_local_receiver_kt_traced(
        ctx.index,
        ctx.current_url,
        clean,
        ctx.pos,
        ctx.source,
        ctx.root,
        ctx.depth,
        ctx.tracer,
    ) {
        ctx.tracer
            .record_step(|| common::concat_str!("Resolved local symbol `", clean, "`"));
        return Some(local_type);
    }

    // Only members need a scope check. Resolving enclosing lambdas for an
    // unknown or top-level name can recursively repeat argument inference.
    let has_members = ctx.index.name_to_decls.get(clean).is_some_and(|decls| {
        decls.iter().any(|(url, decl)| {
            decl.container_name.is_some() && (!decl.is_private || url.as_ref() == ctx.current_url)
        })
    });
    let enclosing_classes = if has_members {
        super::scope_function::collect_visible_containers_depth(
            ctx.index, ctx.root, ctx.pos, ctx.source, ctx.depth,
        )
    } else {
        Default::default()
    };
    let is_visible = |url: &Url, decl: &DeclarationItem| {
        if decl.is_private && url != ctx.current_url {
            return false;
        }
        decl.container_name
            .as_ref()
            .is_none_or(|c| enclosing_classes.contains(c.as_str()))
    };

    if let Some(type_name) =
        resolve_type_by_imports_or_package(ctx.index, ctx.current_url, clean, &is_visible)
    {
        ctx.tracer.record_step(|| {
            common::concat_str!(
                "Resolved symbol `",
                clean,
                "` via imports or package to `",
                &type_name,
                "`"
            )
        });
        let parsed = super::types::parse_type_signature(&type_name)?;
        if promote_companion
            && let Some(comp) = resolve_companion_object_type(ctx.index, ctx.current_url, &parsed)
        {
            return Some(comp);
        }
        return Some(parsed);
    }

    resolve_from_declarations(ctx.index, clean, is_visible, ctx.tracer)
        .or_else(|| resolve_builtin_primitive(clean, ctx.tracer))
}

fn resolve_from_declarations(
    index: &WorkspaceIndex,
    clean: &str,
    is_visible: impl Fn(&Url, &DeclarationItem) -> bool,
    tracer: &mut Tracer,
) -> Option<KotlinType> {
    index.name_to_decls.get(clean).and_then(|decls| {
        decls.iter().find_map(|(url, d)| {
            if !is_visible(url.as_ref(), d) {
                return None;
            }
            let ret = if let Some(sig_info) = super::signature::SignatureInfo::from_decl(d) {
                sig_info.return_type.as_ref().map(|t| t.to_string())
            } else {
                d.signature
                    .as_deref()
                    .and_then(crate::syntax::signature::extract_return_type_from_signature)
            };
            ret.and_then(|s| {
                let full = resolve_full_type_name(index, url.as_ref(), &s);
                tracer.record_step(|| {
                    common::concat_str!(
                        "Resolved declaration `",
                        clean,
                        "` with return type `",
                        &full,
                        "`"
                    )
                });
                super::types::parse_type_signature(&full)
            })
        })
    })
}

fn resolve_builtin_primitive(clean: &str, tracer: &mut Tracer) -> Option<KotlinType> {
    crate::inference::model::PrimitiveType::from_name(clean).map(|prim| {
        tracer.record_step(|| common::concat_str!("Resolved built-in primitive `", clean, "`"));
        if prim == crate::inference::model::PrimitiveType::Nothing {
            KotlinType::Nothing
        } else {
            KotlinType::Primitive(prim)
        }
    })
}
