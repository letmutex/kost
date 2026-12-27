use tower_lsp::lsp_types::Location;

use super::definition::DefinitionQuery;
use super::definition_match::{pick_best_match_scored, pick_best_match_with_overload};
use crate::indexer::{DeclarationItem, DeclarationRef, FileSymbols, WorkspaceIndex, is_source_url};
use crate::inference::KotlinType;

fn find_explicit_import_definition(
    query: &DefinitionQuery<'_>,
    current_file: Option<&FileSymbols>,
) -> Option<(Location, bool)> {
    let index = query.index;
    let symbol_name = query.symbol_name;
    let file_symbols = current_file?;
    let mut partial_fallback = None;
    for import in &file_symbols.imports {
        let is_alias = import.alias.as_deref() == Some(symbol_name);
        let is_explicit = !import.is_star
            && import.alias.is_none()
            && (import.path.ends_with(symbol_name)
                && (import.path.len() == symbol_name.len()
                    || import.path.as_bytes()[import.path.len() - symbol_name.len() - 1] == b'.'));
        if is_alias || is_explicit {
            let target_name = if is_alias {
                import.path.rsplit('.').next().unwrap_or(symbol_name)
            } else {
                symbol_name
            };
            if let Some(target_decls) = index.name_to_decls.get(target_name) {
                let import_pkg = import.path.rsplit_once('.').map(|(pkg, _)| pkg);
                if let Some((loc, is_strict)) = pick_best_match_scored(
                    target_decls.iter().filter(|(url, decl)| {
                        !decl.is_private
                            && import_pkg.is_none_or(|pkg| {
                                index
                                    .files
                                    .get(url.as_ref())
                                    .and_then(|file_syms| file_syms.package_name.as_deref())
                                    == Some(pkg)
                            })
                    }),
                    query.is_call,
                    query.raw_args,
                    query.inferred_types,
                    index,
                    query.target_location,
                ) {
                    if is_strict {
                        return Some((loc, true));
                    }
                    partial_fallback.get_or_insert((loc, false));
                }
            }
        }
    }
    partial_fallback
}

fn find_star_import_definition<F>(
    current_file: &FileSymbols,
    decls: &[DeclarationRef],
    query: &DefinitionQuery<'_>,
    is_visible: &F,
) -> Option<(Location, bool)>
where
    F: Fn(&DeclarationItem) -> bool,
{
    let index = query.index;
    if !current_file.imports.iter().any(|import| import.is_star) {
        return None;
    }
    pick_best_match_scored(
        decls.iter().filter(|(url, decl)| {
            !decl.is_private
                && is_visible(decl)
                && index
                    .files
                    .get(url.as_ref())
                    .and_then(|file_syms| file_syms.package_name.as_deref())
                    .is_some_and(|pkg| {
                        current_file
                            .imports
                            .iter()
                            .any(|import| import.is_star && import.path == pkg)
                    })
        }),
        query.is_call,
        query.raw_args,
        query.inferred_types,
        index,
        query.target_location,
    )
}

pub fn find_imported_or_same_package_definition<F>(
    query: &DefinitionQuery<'_>,
    current_file: Option<&FileSymbols>,
    is_visible: &F,
) -> Option<(Location, bool)>
where
    F: Fn(&DeclarationItem) -> bool,
{
    let index = query.index;
    let symbol_name = query.symbol_name;
    let mut partial_fallback = None;
    if let Some((loc, is_strict)) = find_explicit_import_definition(query, current_file) {
        if is_strict {
            return Some((loc, true));
        }
        partial_fallback = Some((loc, false));
    }

    let Some(decls) = index.name_to_decls.get(symbol_name) else {
        return partial_fallback;
    };
    let current_pkg = current_file.and_then(|file_syms| file_syms.package_name.as_deref());
    if let Some((loc, is_strict)) = pick_best_match_scored(
        decls.iter().filter(|(url, decl)| {
            !decl.is_private
                && is_visible(decl)
                && (current_pkg.is_some() || is_source_url(url))
                && index
                    .files
                    .get(url.as_ref())
                    .and_then(|file_syms| file_syms.package_name.as_deref())
                    == current_pkg
        }),
        query.is_call,
        query.raw_args,
        query.inferred_types,
        index,
        query.target_location,
    ) {
        if is_strict {
            return Some((loc, true));
        }
        partial_fallback.get_or_insert((loc, false));
    }

    if let Some(file_syms) = current_file
        && let Some((loc, is_strict)) =
            find_star_import_definition(file_syms, decls, query, is_visible)
    {
        if is_strict {
            return Some((loc, true));
        }
        partial_fallback.get_or_insert((loc, false));
    }

    partial_fallback
}

pub fn find_global_fallback_definition<F>(
    index: &WorkspaceIndex,
    symbol_name: &str,
    is_call: bool,
    raw_args: &[&str],
    inferred_types: &[Option<KotlinType>],
    is_visible: &F,
    target_location: Option<&Location>,
) -> Option<Location>
where
    F: Fn(&DeclarationItem) -> bool,
{
    let decls = index.name_to_decls.get(symbol_name)?;
    pick_best_match_with_overload(
        decls
            .iter()
            .filter(|(_, decl)| !decl.is_private && is_visible(decl)),
        is_call,
        raw_args,
        inferred_types,
        index,
        target_location,
    )
}
