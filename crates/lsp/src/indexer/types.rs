use ahash::AHashMap;
use smol_str::SmolStr;
use std::collections::hash_map::Entry;
use std::sync::Arc;
use url::Url;

use crate::syntax::symbol_item::DeclarationItem;

pub type DeclarationRef = (Arc<Url>, Arc<DeclarationItem>);

/// Check if a URL represents a Kotlin source file (.kt / .kts) rather than compiled bytecode (.class)
#[inline]
pub fn is_source_url(url: &Url) -> bool {
    !url.as_str().ends_with(".class")
}

pub(crate) fn merge_decl_map(
    target: &mut AHashMap<SmolStr, Vec<DeclarationRef>>,
    source: AHashMap<SmolStr, Vec<DeclarationRef>>,
) {
    if target.is_empty() {
        *target = source;
        return;
    }
    for (key, mut values) in source {
        match target.entry(key) {
            Entry::Occupied(mut entry) => entry.get_mut().append(&mut values),
            Entry::Vacant(entry) => {
                entry.insert(values);
            }
        }
    }
}
