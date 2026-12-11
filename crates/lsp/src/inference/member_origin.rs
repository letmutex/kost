use tower_lsp::lsp_types::{SymbolKind, Url};

use super::qualification::resolve::DEFAULT_KOTLIN_PACKAGES;
use super::types::standard::StandardInterface;
use crate::indexer::{DeclarationItem, ImportItem, WorkspaceIndex};
use crate::syntax::hierarchy::containers_match;
use crate::syntax::signature::extract_receiver_type_from_signature;

#[derive(Debug, Clone)]
pub(crate) struct CandidateContainer {
    pub lookup_key: String,
    pub expected_qualified: Option<String>,
    pub is_direct_receiver: bool,
}

pub(crate) fn is_package_qualified_name(name: &str) -> bool {
    name.split_once('.')
        .is_some_and(|(head, _)| head.chars().next().is_some_and(char::is_lowercase))
}

pub(crate) fn is_companion_object_decl(decl: &DeclarationItem) -> bool {
    decl.kind == SymbolKind::OBJECT
        && (decl.name == "Companion"
            || decl.signature.as_deref().is_some_and(|sig| {
                sig.starts_with("companion") || sig.contains("companion object")
            }))
}

fn push_unique_candidate(
    containers: &mut Vec<CandidateContainer>,
    lookup_key: String,
    expected_qualified: Option<String>,
    is_direct_receiver: bool,
) {
    if !containers.iter().any(|candidate| {
        candidate.lookup_key == lookup_key && candidate.expected_qualified == expected_qualified
    }) {
        containers.push(CandidateContainer {
            lookup_key,
            expected_qualified,
            is_direct_receiver,
        });
    }
}

fn push_supertype_candidates(
    containers: &mut Vec<CandidateContainer>,
    bare: &str,
    index: &WorkspaceIndex,
) {
    for supertype in index.get_all_supertypes(bare) {
        let super_bare = supertype.split('<').next().unwrap_or(&supertype).trim();
        let super_short = super_bare.rsplit('.').next().unwrap_or(super_bare);
        let super_qualified = is_package_qualified_name(super_bare).then(|| super_bare.to_string());
        push_unique_candidate(
            containers,
            supertype.clone(),
            super_qualified.clone(),
            false,
        );
        if super_bare != supertype {
            push_unique_candidate(
                containers,
                super_bare.to_string(),
                super_qualified.clone(),
                false,
            );
        }
        if super_short != super_bare {
            push_unique_candidate(containers, super_short.to_string(), super_qualified, false);
        }
    }
}

fn push_companion_candidates(
    containers: &mut Vec<CandidateContainer>,
    bare: &str,
    short_bare: &str,
    receiver_qualified: Option<&String>,
    index: &WorkspaceIndex,
) {
    let companion_qualified =
        receiver_qualified.map(|qualified| common::concat_str!(qualified, ".Companion"));
    push_unique_candidate(
        containers,
        common::concat_str!(bare, ".Companion"),
        companion_qualified.clone(),
        true,
    );
    if short_bare != bare {
        push_unique_candidate(
            containers,
            common::concat_str!(short_bare, ".Companion"),
            companion_qualified,
            true,
        );
    }
    for key in [bare, short_bare] {
        let Some(decls) = index.container_to_decls.get(key) else {
            continue;
        };
        for (_, decl) in decls {
            if is_companion_object_decl(decl) && decl.name != "Companion" {
                let named_qualified = receiver_qualified
                    .map(|qualified| common::concat_str!(qualified, ".", decl.name.as_str()));
                push_unique_candidate(
                    containers,
                    common::concat_str!(key, ".", decl.name.as_str()),
                    named_qualified,
                    true,
                );
            }
        }
    }
}

pub(crate) fn collect_candidate_containers_with_origin(
    container_type: &str,
    index: &WorkspaceIndex,
) -> Vec<CandidateContainer> {
    let unnull = container_type.trim_end_matches('?').trim();
    let bare = unnull.split('<').next().unwrap_or(unnull).trim();
    let short_bare = bare.rsplit('.').next().unwrap_or(bare);
    let receiver_qualified = is_package_qualified_name(bare).then(|| bare.to_string());

    let mut containers = Vec::new();
    push_unique_candidate(
        &mut containers,
        unnull.to_string(),
        receiver_qualified.clone(),
        true,
    );
    if bare != unnull {
        push_unique_candidate(
            &mut containers,
            bare.to_string(),
            receiver_qualified.clone(),
            true,
        );
    }
    if short_bare != bare {
        push_unique_candidate(
            &mut containers,
            short_bare.to_string(),
            receiver_qualified.clone(),
            true,
        );
    }
    push_supertype_candidates(&mut containers, bare, index);
    push_companion_candidates(
        &mut containers,
        bare,
        short_bare,
        receiver_qualified.as_ref(),
        index,
    );
    containers
}

fn is_type_kind(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::CLASS | SymbolKind::INTERFACE | SymbolKind::OBJECT | SymbolKind::ENUM
    )
}

fn is_default_package_for_type(pkg: &str, short_name: &str) -> bool {
    DEFAULT_KOTLIN_PACKAGES.contains(&pkg)
        || (pkg == "java.util" && StandardInterface::from_name(short_name).is_some())
}

fn is_container_imported(imports: &[ImportItem], decl_pkg: Option<&str>, short_name: &str) -> bool {
    let Some(pkg) = decl_pkg else {
        return false;
    };
    let full = common::concat_str!(pkg, ".", short_name);
    imports.iter().any(|import| {
        if import.is_star {
            import.path.trim_end_matches(".*").trim() == pkg
        } else {
            import.path == full
        }
    })
}

fn is_origin_visible(
    current_url: &Url,
    current_pkg: Option<&str>,
    imports: &[ImportItem],
    decl_url: &Url,
    decl_pkg: Option<&str>,
    short_name: &str,
) -> bool {
    decl_url == current_url
        || decl_pkg == current_pkg
        || decl_pkg.is_some_and(|pkg| is_default_package_for_type(pkg, short_name))
        || decl_url.as_str().contains("kotlin-stdlib")
        || is_container_imported(imports, decl_pkg, short_name)
}

fn format_decl_full_container(decl_pkg: Option<&str>, decl_container: &str) -> String {
    let bare = decl_container
        .split('<')
        .next()
        .unwrap_or(decl_container)
        .trim_end_matches('?')
        .trim();
    match decl_pkg {
        Some(pkg)
            if bare == pkg
                || (bare.starts_with(pkg) && bare.as_bytes().get(pkg.len()) == Some(&b'.')) =>
        {
            bare.to_string()
        }
        Some(pkg) => common::concat_str!(pkg, ".", bare),
        None => bare.to_string(),
    }
}

fn is_standard_equivalent(expected: &str, actual: &str) -> bool {
    let Some((exp_pkg, exp_short)) = expected.rsplit_once('.') else {
        return false;
    };
    let Some((act_pkg, act_short)) = actual.rsplit_once('.') else {
        return false;
    };
    exp_short == act_short
        && StandardInterface::is_standard_package(exp_pkg)
        && StandardInterface::is_standard_package(act_pkg)
}

pub(crate) fn matches_container_origin(
    index: &WorkspaceIndex,
    current_url: &Url,
    candidate: &CandidateContainer,
    decl_url: &Url,
    decl: &DeclarationItem,
) -> bool {
    if decl
        .signature
        .as_deref()
        .and_then(extract_receiver_type_from_signature)
        .is_some()
    {
        return true;
    }
    let Some(decl_container) = decl.container_name.as_deref() else {
        return true;
    };
    let decl_pkg = index
        .files
        .get(decl_url)
        .and_then(|file| file.package_name.as_deref())
        .filter(|pkg| !pkg.is_empty());
    let decl_full = format_decl_full_container(decl_pkg, decl_container);

    if let Some(ref expected) = candidate.expected_qualified {
        return decl_full == expected.as_str() || is_standard_equivalent(expected, &decl_full);
    }
    let lookup_bare = candidate
        .lookup_key
        .split('<')
        .next()
        .unwrap_or(candidate.lookup_key.as_str())
        .trim();
    if lookup_bare.contains('.') && !containers_match(&decl_full, lookup_bare) {
        return false;
    }
    if !candidate.is_direct_receiver {
        return true;
    }
    let Some(current_file) = index.files.get(current_url) else {
        return true;
    };
    let short_name = lookup_bare.split('.').next().unwrap_or(lookup_bare);
    let current_pkg = current_file
        .package_name
        .as_deref()
        .filter(|pkg| !pkg.is_empty());
    let Some(type_decls) = index.name_to_decls.get(short_name) else {
        return true;
    };
    if current_pkg.is_none()
        && type_decls.iter().any(|(type_url, type_decl)| {
            is_type_kind(type_decl.kind)
                && type_decl.container_name.is_none()
                && (!type_decl.is_private || type_url.as_ref() == current_url)
                && index
                    .files
                    .get(type_url.as_ref())
                    .and_then(|file| file.package_name.as_deref())
                    .filter(|pkg| !pkg.is_empty())
                    .is_none()
        })
    {
        return decl_pkg.is_none();
    }
    let has_visible_type = type_decls.iter().any(|(type_url, type_decl)| {
        if !is_type_kind(type_decl.kind)
            || (type_decl.is_private && type_url.as_ref() != current_url)
        {
            return false;
        }
        let type_pkg = index
            .files
            .get(type_url.as_ref())
            .and_then(|file| file.package_name.as_deref())
            .filter(|pkg| !pkg.is_empty());
        is_origin_visible(
            current_url,
            current_pkg,
            &current_file.imports,
            type_url.as_ref(),
            type_pkg,
            short_name,
        )
    });
    !has_visible_type
        || is_origin_visible(
            current_url,
            current_pkg,
            &current_file.imports,
            decl_url,
            decl_pkg,
            short_name,
        )
}
