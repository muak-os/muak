//! Two-phase apply: validate and build candidates, then commit.

use alloc::collections::BTreeSet;
use alloc::sync::Arc;

use reconcile_core::any::ErasedResource;
use reconcile_core::definition::ValidationContext;
use reconcile_core::key::{DEFAULT_NAMESPACE, Key};
use reconcile_core::meta::{Meta, Timestamp, Uid};
use reconcile_core::text::{FieldPath, Reason};

use super::MemoryStore;
use crate::document::Document;
use crate::errors::StoreError;
use crate::events::WatchEvent;
use crate::store::ApplyResult;
use crate::views::ResourceView;

struct Plan {
    key: Key,
    candidate: Box<dyn ErasedResource>,
    created: bool,
}

pub(super) fn run(
    store: &mut MemoryStore,
    documents: &[Document],
    now: Timestamp,
) -> Result<ApplyResult, StoreError> {
    let mut seen = BTreeSet::new();
    for document in documents {
        if !seen.insert((document.kind, document.name)) {
            return Err(StoreError::Duplicate);
        }
    }

    let mut plans = Vec::new();
    let mut next_uid = store.next_uid;
    for document in documents {
        let definition = store.definition(document.kind)?;
        if document.api_version != definition.api_version() {
            return Err(unknown_api_version());
        }
        let spec = document.spec.as_ref();
        if spec.type_id() != definition.spec_type() {
            return Err(StoreError::TypeMismatch);
        }
        let context = ValidationContext::new(DEFAULT_NAMESPACE, document.name);
        definition
            .validate(spec, &context)
            .map_err(|error| StoreError::Invalid {
                field: error.field,
                reason: error.reason,
            })?;

        let key = Key::new(DEFAULT_NAMESPACE, document.kind, document.name);
        let Some(existing) = store.resources.get(&key) else {
            let uid = allocate_uid(next_uid)?;
            let meta = Meta::new(key, Uid::new(uid), now);
            let candidate = definition
                .make(meta, spec)
                .ok_or(StoreError::TypeMismatch)?;
            next_uid = uid.checked_add(1).ok_or_else(exhausted_uid)?;
            plans.push(Plan {
                key,
                candidate,
                created: true,
            });
            continue;
        };
        match definition.spec_changed(existing.as_ref(), spec) {
            Some(false) => continue,
            Some(true) => {}
            None => return Err(StoreError::TypeMismatch),
        }
        if existing.meta().deletion_timestamp.is_some() {
            return Err(StoreError::Conflict);
        }
        let mut candidate = existing.clone_box();
        if definition.set_spec(candidate.as_mut(), spec).is_none() {
            return Err(StoreError::TypeMismatch);
        }
        let generation = candidate.meta().generation.next();
        candidate.meta_mut().generation = generation;
        plans.push(Plan {
            key,
            candidate,
            created: false,
        });
    }

    let result = commit(store, plans, now);
    store.next_uid = next_uid;

    Ok(result)
}

fn commit(store: &mut MemoryStore, plans: Vec<Plan>, now: Timestamp) -> ApplyResult {
    let mut result = ApplyResult::default();
    for mut plan in plans {
        let version = store.next_version();
        plan.candidate.meta_mut().resource_version = version;
        plan.candidate.meta_mut().updated_at = now;
        let inserted = Arc::from(plan.candidate);
        let new = ResourceView::shared(Arc::clone(&inserted));
        let key = plan.key;
        store.resources.insert(key, inserted);

        if plan.created {
            store.record(key.kind, version, &WatchEvent::Added(new));
            result.created.push(key);
        } else {
            store.record(key.kind, version, &WatchEvent::Modified { new });
            result.updated.push(key);
        }
    }
    result.resource_version = store.resource_version;

    result
}

const fn allocate_uid(current: u64) -> Result<u64, StoreError> {
    if current == u64::MAX {
        return Err(exhausted_uid());
    }

    Ok(current)
}

const fn exhausted_uid() -> StoreError {
    StoreError::Invalid {
        field: FieldPath::new("uid"),
        reason: Reason::new("Exhausted"),
    }
}

const fn unknown_api_version() -> StoreError {
    StoreError::Invalid {
        field: FieldPath::new("api_version"),
        reason: Reason::new("UnknownApiVersion"),
    }
}
