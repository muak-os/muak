//! Conversion of API resources into controller metadata and models.

use anyhow::anyhow;
use net_controller::effects::LinkEffect;
use net_controller::logic::FINALIZER;
use net_resource::model::{Link, LinkSpec, LinkStatus};
use net_resource::wire::{LinkSpecJson, LinkStatusJson};
use reconcile_api::remote::Client;
use reconcile_api::specs::{SpecJson as _, StatusJson as _};
use reconcile_api::wire::{FinalizerJson, PreconditionJson, ResourceJson, StatusUpdateJson};
use reconcile_core::key::{DEFAULT_NAMESPACE, Key, Name};
use reconcile_core::meta::{Generation, Meta, ResourceVersion, Timestamp, Uid};
use reconcile_core::resource::Resource as _;
use reconcile_core::spec::Conditioned as _;
use reconcile_core::{finalizer, owner};
use reconcile_runtime::stages::{Action, StepBuffer};

/// Plural name the resource API serves links under.
pub(crate) const PLURAL: &str = "links";

pub(crate) fn key(resource: &ResourceJson) -> anyhow::Result<Key> {
    let name = Name::new(&resource.name)
        .map_err(|error| anyhow!("invalid link resource name: {error}"))?;

    Ok(Key::new(DEFAULT_NAMESPACE, Link::KIND, name))
}

pub(crate) fn meta(resource: &ResourceJson, key: &Key) -> Meta {
    let mut finalizers = finalizer::Set::default();
    if resource.finalizers.iter().any(|entry| entry == FINALIZER) {
        let _inserted = finalizers.insert(FINALIZER);
    }

    Meta {
        key: *key,
        uid: Uid::new(resource.uid),
        generation: Generation::new(resource.generation),
        resource_version: ResourceVersion::new(resource.resource_version),
        observed_generation: Generation::new(resource.observed_generation),
        deletion_timestamp: resource.deletion_timestamp.map(Timestamp::new),
        finalizers,
        owner_refs: owner::Set::default(),
        created_at: Timestamp::new(resource.created_at),
        updated_at: Timestamp::new(resource.updated_at),
    }
}

pub(crate) fn spec(resource: &ResourceJson) -> anyhow::Result<LinkSpec> {
    let decoded = LinkSpecJson
        .decode(&resource.spec)
        .map_err(|error| anyhow!("invalid link spec: {error}"))?;

    decoded
        .downcast_ref::<LinkSpec>()
        .cloned()
        .ok_or_else(|| anyhow!("link spec has the wrong type"))
}

pub(crate) fn status(resource: &ResourceJson) -> anyhow::Result<LinkStatus> {
    let decoded = LinkStatusJson
        .decode(&resource.status)
        .map_err(|error| anyhow!("invalid link status: {error}"))?;

    decoded
        .downcast_ref::<LinkStatus>()
        .cloned()
        .ok_or_else(|| anyhow!("link status has the wrong type"))
}

pub(crate) async fn apply_status(
    client: &Client,
    view: &ResourceJson,
    status: &mut LinkStatus,
    buffer: &StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
) -> anyhow::Result<()> {
    if buffer.conditions().is_empty() {
        return Ok(());
    }
    let before = status.clone();
    for condition in buffer.conditions().iter() {
        let _inserted = status
            .conditions_mut()
            .set(*condition, condition.last_transition_time);
    }
    if !needs_write(&before, status, view) {
        return Ok(());
    }
    let status = LinkStatusJson
        .encode(status)
        .map_err(|error| anyhow!("invalid link status: {error}"))?;
    let update = StatusUpdateJson {
        observed_generation: view.generation,
        status,
    };
    let _version = client
        .update_status(PLURAL, view.name.as_str(), &update)
        .await?;

    Ok(())
}

pub(crate) async fn apply_actions(
    client: &Client,
    key: &Key,
    buffer: &StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
) -> anyhow::Result<()> {
    for action in buffer.actions() {
        match *action {
            Action::AddFinalizer(name) => {
                let request = FinalizerJson {
                    finalizer: name.to_owned(),
                    precondition: PreconditionJson {
                        uid: None,
                        resource_version: None,
                    },
                };
                let _version = client
                    .add_finalizer(PLURAL, key.name.as_str(), &request)
                    .await?;
            }
            Action::RemoveFinalizer(name) => {
                let _version = client
                    .remove_finalizer(PLURAL, key.name.as_str(), name)
                    .await?;
            }
        }
    }

    Ok(())
}

fn needs_write(before: &LinkStatus, status: &LinkStatus, view: &ResourceJson) -> bool {
    *status != *before || view.observed_generation != view.generation
}

#[cfg(test)]
mod tests {
    use reconcile_core::condition::{Condition, State, Type};
    use reconcile_core::meta::ResourceVersion;
    use reconcile_core::text::{Message, Reason};

    use super::*;

    const REASON: Reason = Reason::new("Ready");
    const MESSAGE: Message = Message::new("link exists");

    fn resource(name: &str) -> ResourceJson {
        let spec = LinkSpecJson
            .encode(&LinkSpec::default())
            .expect("encodable link spec");
        let status = LinkStatusJson
            .encode(&LinkStatus::default())
            .expect("encodable link status");

        ResourceJson {
            api_version: String::from("muak/v1"),
            namespace: String::from("default"),
            kind: Link::KIND.as_str().to_owned(),
            name: name.to_owned(),
            uid: 7,
            generation: 3,
            resource_version: 11,
            observed_generation: 2,
            deletion_timestamp: None,
            finalizers: Vec::new(),
            owner_refs: Vec::new(),
            created_at: 100,
            updated_at: 200,
            spec,
            status,
        }
    }

    fn condition(state: State) -> Condition {
        Condition {
            type_: Type::READY,
            status: state,
            reason: REASON,
            message: MESSAGE,
            observed_generation: Generation::new(3),
            last_transition_time: Timestamp::new(150),
        }
    }

    #[test]
    fn key_uses_the_default_namespace_and_link_kind() {
        // ARRANGE
        let view = resource("muak0");
        let name = Name::new("muak0").expect("valid name");

        // ACT
        let key = key(&view).expect("valid key");

        // ASSERT
        assert_eq!(key, Key::new(DEFAULT_NAMESPACE, Link::KIND, name));
    }

    #[test]
    fn key_rejects_an_invalid_name() {
        // ARRANGE
        let view = resource("");

        // ACT
        let key = key(&view);

        // ASSERT
        let _error = key.expect_err("an empty name must be rejected");
    }

    #[test]
    fn meta_copies_generation_uid_and_timestamps() {
        // ARRANGE
        let view = resource("muak0");
        let key = key(&view).expect("valid key");

        // ACT
        let meta = meta(&view, &key);

        // ASSERT
        assert_eq!(meta.uid, Uid::new(7));
        assert_eq!(meta.generation, Generation::new(3));
        assert_eq!(meta.resource_version, ResourceVersion::new(11));
        assert_eq!(meta.observed_generation, Generation::new(2));
        assert_eq!(meta.created_at, Timestamp::new(100));
        assert_eq!(meta.updated_at, Timestamp::new(200));
        assert_eq!(meta.deletion_timestamp, None);
        assert!(meta.finalizers.is_empty());
        assert!(meta.owner_refs.is_empty());
    }

    #[test]
    fn meta_includes_the_finalizer_only_when_present() {
        // ARRANGE
        let mut view = resource("muak0");
        view.finalizers = vec![String::from(FINALIZER), String::from("other")];
        let key = key(&view).expect("valid key");

        // ACT
        let meta = meta(&view, &key);

        // ASSERT
        assert!(meta.finalizers.contains(FINALIZER));
        assert_eq!(meta.finalizers.len(), 1);
    }

    #[test]
    fn spec_and_status_decode_valid_json() {
        // ARRANGE
        let view = resource("muak0");

        // ACT
        let spec = spec(&view);
        let status = status(&view);

        // ASSERT
        assert_eq!(spec.expect("decodable spec"), LinkSpec::default());
        assert_eq!(status.expect("decodable status"), LinkStatus::default());
    }

    #[test]
    fn spec_rejects_a_status_document() {
        // ARRANGE
        let mut view = resource("muak0");
        view.spec = LinkStatusJson
            .encode(&LinkStatus::default())
            .expect("encodable link status");

        // ACT
        let spec = spec(&view);

        // ASSERT
        let _error = spec.expect_err("a status document must not decode as a spec");
    }

    #[test]
    fn status_rejects_a_non_object_document() {
        // ARRANGE
        let mut view = resource("muak0");
        view.status = true.into();

        // ACT
        let status = status(&view);

        // ASSERT
        let _error = status.expect_err("a non-object document must not decode as a status");
    }

    #[test]
    fn changed_condition_triggers_a_write() {
        // ARRANGE
        let mut view = resource("muak0");
        view.observed_generation = view.generation;
        let mut status = LinkStatus {
            ready: true,
            ..LinkStatus::default()
        };
        let before = status.clone();
        let _inserted = status
            .conditions_mut()
            .set(condition(State::True), Timestamp::new(150));

        // ACT
        let write = needs_write(&before, &status, &view);

        // ASSERT
        assert!(write);
    }

    #[test]
    fn stale_observed_generation_triggers_a_write() {
        // ARRANGE
        let view = resource("muak0");
        let status = LinkStatus {
            ready: true,
            ..LinkStatus::default()
        };
        let before = status.clone();

        // ACT
        let write = needs_write(&before, &status, &view);

        // ASSERT
        assert!(write);
    }

    #[test]
    fn converged_status_is_not_written() {
        // ARRANGE
        let mut view = resource("muak0");
        view.observed_generation = view.generation;
        let mut status = LinkStatus {
            ready: true,
            ..LinkStatus::default()
        };
        let _inserted = status
            .conditions_mut()
            .set(condition(State::True), Timestamp::new(150));
        let before = status.clone();

        // ACT
        let write = needs_write(&before, &status, &view);

        // ASSERT
        assert!(!write);
    }
}
