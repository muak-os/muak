//! Snapshot restoration with metadata invariants and raw entry preservation.

mod entry;
mod finalizers;

use alloc::collections::BTreeSet;

use reconcile_core::SNAPSHOT_API_VERSION;
use reconcile_core::meta::{Resource, ResourceKey, ResourceVersion, Uid};
use reconcile_core::registry::Registry;
use serde_json::{Map, Value};

use super::Store;
use crate::failure::StoreError;

const SNAPSHOT_FIELDS: [&str; 4] = ["api_version", "resource_version", "next_uid", "resource"];

pub(super) fn run(registry: Registry, snapshot: &Value) -> Result<Store, StoreError> {
    let object = snapshot
        .as_object()
        .ok_or_else(|| invalid("snapshot", "expected an object"))?;
    for key in object.keys() {
        if !SNAPSHOT_FIELDS.contains(&key.as_str()) {
            return Err(invalid("snapshot", format!("unknown field `{key}`")));
        }
    }
    let api_version = object
        .get("api_version")
        .ok_or_else(|| invalid("snapshot", "missing field `api_version`"))?
        .as_str()
        .ok_or_else(|| invalid("snapshot", "field `api_version` must be a string"))?;
    if api_version != SNAPSHOT_API_VERSION {
        return Err(invalid("snapshot", "unsupported api_version"));
    }
    let resource_version = ResourceVersion::new(required_u64(object, "resource_version")?);
    let next_uid = Uid::new(required_u64(object, "next_uid")?);
    let mut store = Store::new(registry);
    store.resource_version = resource_version;
    store.next_uid = next_uid;
    store.history_floor = resource_version;
    if let Some(resources) = object.get("resource") {
        let resources = resources
            .as_array()
            .ok_or_else(|| invalid("snapshot", "field `resource` must be an array"))?;
        let mut seen_uids = BTreeSet::new();
        let mut seen_keys = BTreeSet::new();
        let mut max_uid = None;
        for (index, value) in resources.iter().enumerate() {
            let entry = entry::parse(value, index)?;
            apply(
                &mut store,
                entry,
                value,
                resource_version,
                &mut seen_uids,
                &mut seen_keys,
                &mut max_uid,
            )?;
        }
        if let Some(max_uid) = max_uid
            && next_uid <= max_uid
        {
            return Err(invalid(
                "snapshot",
                "next_uid must be greater than the maximum uid",
            ));
        }
    }

    Ok(store)
}

fn apply(
    store: &mut Store,
    entry: entry::Record,
    raw: &Value,
    snapshot_version: ResourceVersion,
    seen_uids: &mut BTreeSet<Uid>,
    seen_keys: &mut BTreeSet<ResourceKey>,
    max_uid: &mut Option<Uid>,
) -> Result<(), StoreError> {
    let context = entry.context;
    if entry.meta.resource_version > snapshot_version {
        return Err(invalid(
            &context,
            "resource_version exceeds snapshot resource_version",
        ));
    }
    if !seen_uids.insert(entry.meta.uid) {
        return Err(invalid(&context, "duplicate uid"));
    }
    let key = ResourceKey::new(entry.api_version, entry.kind, entry.name);
    if !seen_keys.insert(key.clone()) {
        return Err(invalid(&context, "duplicate resource"));
    }
    *max_uid = Some(max_uid.map_or(entry.meta.uid, |max| max.max(entry.meta.uid)));
    let Some(definition) = store.registry.by_api_kind(&key.api_version, &key.kind) else {
        store.unregistered.insert(key, raw.clone());
        return Ok(());
    };
    definition
        .validate_name(key.name.as_str())
        .map_err(|errors| invalid(&context, errors.to_string()))?;
    let spec = definition
        .validate_spec(&entry.spec)
        .map_err(|errors| invalid(&context, errors.to_string()))?;
    let status = match (definition.has_status(), entry.status) {
        (true, Some(status)) => Some(
            definition
                .validate_status(&status)
                .map_err(|errors| invalid(&context, errors.to_string()))?,
        ),
        (true, None) => return Err(invalid(&context, "missing status")),
        (false, Some(_)) => return Err(invalid(&context, "unexpected status")),
        (false, None) => None,
    };
    store
        .resources
        .insert(key, Resource::new(entry.meta, spec, status));

    Ok(())
}

fn required_u64(object: &Map<String, Value>, key: &str) -> Result<u64, StoreError> {
    let value = object
        .get(key)
        .ok_or_else(|| invalid("snapshot", format!("missing field `{key}`")))?;

    value.as_u64().ok_or_else(|| {
        invalid(
            "snapshot",
            format!("field `{key}` must be an unsigned integer"),
        )
    })
}

pub(super) fn invalid<M: Into<String>>(context: &str, message: M) -> StoreError {
    StoreError::InvalidSnapshot {
        context: String::from(context),
        message: message.into(),
    }
}
