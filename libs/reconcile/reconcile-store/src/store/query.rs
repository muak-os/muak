//! Borrowed read operations for individual resources and paged lists.

use alloc::collections::BTreeMap;

use reconcile_core::meta::{Resource, ResourceKey};
use reconcile_core::name::Name;

use super::{Store, support};
use crate::failure::StoreError;
use crate::types::{ListResult, MAX_LIST_LIMIT, ResourceView};

pub(super) fn get<'a>(
    store: &'a Store,
    api_version: &str,
    collection: &str,
    name: &Name,
) -> Result<ResourceView<'a>, StoreError> {
    let definition = support::definition_for_collection(store, api_version, collection)?;
    let key = support::key_for(definition, name);
    let Some((stored_key, resource)) = store.resources.get_key_value(&key) else {
        return Err(StoreError::NotFound);
    };

    Ok(ResourceView {
        key: stored_key,
        resource,
    })
}

pub(super) fn list<'a>(
    store: &'a Store,
    api_version: &str,
    collection: &str,
    limit: Option<usize>,
    continue_token: Option<&Name>,
) -> Result<ListResult<'a>, StoreError> {
    let definition = support::definition_for_collection(store, api_version, collection)?;
    let limit = validate_limit(limit)?;
    let (items, continue_token) = collect_items(
        &store.resources,
        &definition.api_version,
        &definition.kind,
        limit,
        continue_token,
    );

    Ok(ListResult {
        items,
        resource_version: store.resource_version,
        continue_token,
    })
}

fn collect_items<'a>(
    resources: &'a BTreeMap<ResourceKey, Resource>,
    api_version: &str,
    kind: &str,
    limit: usize,
    continue_token: Option<&Name>,
) -> (Vec<ResourceView<'a>>, Option<Name>) {
    let mut items = Vec::new();
    let mut more = false;
    for (key, resource) in resources {
        if key.api_version != api_version || key.kind != kind {
            continue;
        }
        if continue_token.is_some_and(|token| key.name.as_str() <= token.as_str()) {
            continue;
        }
        if items.len() == limit {
            more = true;
            break;
        }
        items.push(ResourceView { key, resource });
    }
    let continue_token = if more {
        items.last().map(|view| view.key.name.clone())
    } else {
        None
    };

    (items, continue_token)
}

const fn validate_limit(limit: Option<usize>) -> Result<usize, StoreError> {
    if let Some(value) = limit {
        if value == 0 || value > MAX_LIST_LIMIT {
            return Err(StoreError::InvalidLimit(value));
        }

        return Ok(value);
    }

    Ok(MAX_LIST_LIMIT)
}
