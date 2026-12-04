use tower_lsp::lsp_types::{Location, SymbolKind, Url};

use crate::indexer::{DeclarationItem, DeclarationRef, is_source_url};
use crate::inference::overload::{OverloadScore, score_overload_candidate_parsed};
use crate::syntax::ast_call_view::parse_call_arg;

pub fn matches_context_role(kind: SymbolKind, is_call: bool) -> bool {
    if is_call {
        matches!(kind, SymbolKind::FUNCTION | SymbolKind::CONSTRUCTOR)
    } else {
        matches!(
            kind,
            SymbolKind::PROPERTY
                | SymbolKind::VARIABLE
                | SymbolKind::ENUM
                | SymbolKind::ENUM_MEMBER
                | SymbolKind::FIELD
                | SymbolKind::CLASS
                | SymbolKind::OBJECT
                | SymbolKind::INTERFACE
                | SymbolKind::TYPE_PARAMETER
        )
    }
}

pub fn pick_best_declaration<'a>(
    iter: impl Iterator<Item = &'a DeclarationItem>,
    is_call: bool,
) -> Option<&'a DeclarationItem> {
    let mut best_role_match = None;
    let mut best_expect_fallback = None;
    let mut fallback = None;
    for decl in iter {
        if matches_context_role(decl.kind, is_call) {
            if decl.is_expect {
                return Some(decl);
            }
            best_role_match.get_or_insert(decl);
        } else if decl.is_expect {
            best_expect_fallback.get_or_insert(decl);
        } else if fallback.is_none() {
            fallback = Some(decl);
        }
    }
    best_role_match.or(best_expect_fallback).or(fallback)
}

/// Choose the best matching location, preferring source files (.kt / .kts) over bytecode (.class),
/// `expect` declarations over `actual` declarations, and matching syntactic role.
pub fn pick_best_match<'a>(
    iter: impl Iterator<Item = &'a DeclarationRef>,
    is_call: bool,
) -> Option<Location> {
    let mut best_source_matched = None;
    let mut best_source_expect_fallback = None;
    let mut best_source_fallback = None;
    let mut best_bytecode_matched = None;
    let mut best_bytecode_fallback = None;

    for (url, decl) in iter {
        let is_src = is_source_url(url);
        let matches_role = matches_context_role(decl.kind, is_call);
        let loc = Location {
            uri: (**url).clone(),
            range: decl.selection_range,
        };

        if is_src && matches_role {
            if decl.is_expect {
                return Some(loc);
            }
            best_source_matched.get_or_insert(loc);
        } else if is_src && decl.is_expect {
            best_source_expect_fallback.get_or_insert(loc);
        } else if is_src {
            best_source_fallback.get_or_insert(loc);
        } else if matches_role {
            best_bytecode_matched.get_or_insert(loc);
        } else {
            best_bytecode_fallback.get_or_insert(loc);
        }
    }

    best_source_matched
        .or(best_source_expect_fallback)
        .or(best_bytecode_matched)
        .or(best_source_fallback)
        .or(best_bytecode_fallback)
}

fn is_preferred_decl(
    decl: &DeclarationItem,
    score: OverloadScore,
    best: Option<(&DeclarationItem, OverloadScore)>,
    current_url: Option<&Url>,
    target_location: Option<&Location>,
) -> bool {
    let Some((best_decl, best_score)) = best else {
        return true;
    };
    score > best_score
        || (score == best_score
            && target_location.is_some_and(|target_loc| {
                current_url.is_none_or(|url| url == &target_loc.uri)
                    && decl.selection_range == target_loc.range
                    && best_decl.selection_range != target_loc.range
            }))
}

pub fn pick_best_decl_with_overload<'a>(
    iter: impl Iterator<Item = &'a DeclarationItem>,
    is_call: bool,
    raw_args: &[&str],
    inferred_types: &[Option<crate::inference::KotlinType>],
    index: &crate::indexer::WorkspaceIndex,
    current_url: Option<&Url>,
    target_location: Option<&Location>,
) -> Option<(&'a DeclarationItem, bool)> {
    if !is_call {
        return pick_best_declaration(iter, is_call).map(|decl| (decl, true));
    }
    let items: Vec<&'a DeclarationItem> = iter.collect();
    let call_args: Vec<_> = raw_args.iter().map(|a| parse_call_arg(a)).collect();
    let mut best: Option<(&'a DeclarationItem, OverloadScore)> = None;
    for decl in &items {
        if let Some(score) =
            score_overload_candidate_parsed(decl, true, &call_args, inferred_types, index)
            && is_preferred_decl(
                decl,
                score,
                best.as_ref().copied(),
                current_url,
                target_location,
            )
        {
            best = Some((decl, score));
        }
    }
    if let Some((decl, score)) = best {
        Some((decl, score.is_strict_match()))
    } else if raw_args.is_empty() {
        pick_best_declaration(items.into_iter(), is_call).map(|decl| (decl, false))
    } else {
        None
    }
}

pub(crate) fn is_preferred_match(
    cand: &DeclarationRef,
    score: OverloadScore,
    best: Option<(&DeclarationRef, OverloadScore)>,
    target_location: Option<&Location>,
) -> bool {
    let Some((best_cand, best_score)) = best else {
        return true;
    };
    if score != best_score {
        return score > best_score;
    }
    if let Some(target_loc) = target_location {
        let cand_is_target =
            cand.0.as_ref() == &target_loc.uri && cand.1.selection_range == target_loc.range;
        let best_is_target = best_cand.0.as_ref() == &target_loc.uri
            && best_cand.1.selection_range == target_loc.range;
        if cand_is_target != best_is_target {
            return cand_is_target;
        }
    }
    cand.1.is_expect && !best_cand.1.is_expect
}

pub fn pick_best_match_with_overload<'a>(
    iter: impl Iterator<Item = &'a DeclarationRef>,
    is_call: bool,
    raw_args: &[&str],
    inferred_types: &[Option<crate::inference::KotlinType>],
    index: &crate::indexer::WorkspaceIndex,
    target_location: Option<&Location>,
) -> Option<Location> {
    pick_best_match_scored(
        iter,
        is_call,
        raw_args,
        inferred_types,
        index,
        target_location,
    )
    .map(|(loc, _)| loc)
}

pub(crate) fn pick_best_match_scored<'a>(
    iter: impl Iterator<Item = &'a DeclarationRef>,
    is_call: bool,
    raw_args: &[&str],
    inferred_types: &[Option<crate::inference::KotlinType>],
    index: &crate::indexer::WorkspaceIndex,
    target_location: Option<&Location>,
) -> Option<(Location, bool)> {
    if !is_call {
        return pick_best_match(iter, is_call).map(|loc| (loc, true));
    }
    let items: Vec<&'a DeclarationRef> = iter.collect();
    let call_args: Vec<_> = raw_args.iter().map(|a| parse_call_arg(a)).collect();
    if raw_args.is_empty() && items.iter().any(|c| is_source_url(&c.0)) {
        let mut best_src: Option<(&'a DeclarationRef, OverloadScore)> = None;
        for cand in items.iter().filter(|c| is_source_url(&c.0)) {
            if let Some(score) = score_overload_candidate_parsed(
                cand.1.as_ref(),
                true,
                &call_args,
                inferred_types,
                index,
            ) && is_preferred_match(cand, score, best_src.as_ref().copied(), target_location)
            {
                best_src = Some((cand, score));
            }
        }
        if let Some((best_ref, score)) = best_src {
            return Some((
                Location::new((*best_ref.0).clone(), best_ref.1.selection_range),
                score.is_strict_match(),
            ));
        }
    }
    let mut best: Option<(&'a DeclarationRef, OverloadScore)> = None;
    for cand in &items {
        let is_src = is_source_url(&cand.0);
        if let Some(score) = score_overload_candidate_parsed(
            cand.1.as_ref(),
            is_src,
            &call_args,
            inferred_types,
            index,
        ) && is_preferred_match(cand, score, best.as_ref().copied(), target_location)
        {
            best = Some((cand, score));
        }
    }
    if let Some((best_ref, score)) = best {
        return Some((
            Location::new((*best_ref.0).clone(), best_ref.1.selection_range),
            score.is_strict_match(),
        ));
    }
    pick_best_match(items.into_iter(), is_call).map(|loc| (loc, false))
}
