//! Status subresource updates with observed generation monotonicity.

use reconcile_core::meta::{Generation, Resource, ResourceKey, ResourceVersion, Timestamp};
use serde_json::Value;

use super::commit::{self, Pending};
use super::{Store, support};
use crate::events::WatchEvent;
use crate::failure::{PersistError, StoreError};
use crate::types::{Precondition, ResourceSnapshot, ResourceTarget};

pub(super) fn run<F>(
    store: &mut Store,
    target: ResourceTarget<'_>,
    precondition: Precondition,
    observed_generation: Generation,
    status: &Value,
    now: Timestamp,
    persist: &mut F,
) -> Result<ResourceVersion, StoreError>
where
    F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
{
    let definition = support::definition_for_kind(store, target.api_version, target.kind)?;
    if !definition.has_status() {
        return Err(StoreError::NoStatusSubresource);
    }
    let key = support::key_for(definition, target.name);
    let Some(existing) = store.resources.get(&key) else {
        return Err(StoreError::NotFound);
    };
    support::check_precondition(precondition, &existing.meta)?;
    let normalized = definition
        .validate_status(status)
        .map_err(StoreError::Invalid)?;
    if observed_generation > existing.meta.generation {
        return Err(StoreError::AheadOfGeneration {
            generation: existing.meta.generation,
            requested: observed_generation,
        });
    }
    if observed_generation < existing.meta.observed_generation {
        return Err(StoreError::StaleObservedGeneration {
            stored: existing.meta.observed_generation,
            requested: observed_generation,
        });
    }
    if observed_generation == existing.meta.observed_generation
        && existing.status.as_ref() == Some(&normalized)
    {
        return Ok(existing.meta.resource_version);
    }
    let mut resource = existing.clone();
    let mut pending = Pending::new(store.resource_version, store.next_uid);
    let resource_version = pending.bump_version();
    resource.status = Some(normalized);
    resource.meta.observed_generation = observed_generation;
    resource.meta.resource_version = resource_version;
    resource.meta.updated_at = now;
    let event = WatchEvent::Modified(snapshot(&key, &resource));
    pending.upsert(key, resource, event);
    commit::run(store, pending, persist)?;

    Ok(resource_version)
}

fn snapshot(key: &ResourceKey, resource: &Resource) -> ResourceSnapshot {
    ResourceSnapshot {
        key: key.clone(),
        resource: resource.clone(),
    }
}
