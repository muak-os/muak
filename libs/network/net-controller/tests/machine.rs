//! Behaviour tests for the link state machine.

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use net_controller::effects::{EffectId, LinkEffect};
    use net_controller::logic::{FINALIZER, LinkInput, LinkMachine, RETRY_DELAY};
    use net_resource::model::{Link, LinkKind, LinkSpec, LinkStatus};
    use net_resource::strings::{self, TEXTS};
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::key::{DEFAULT_NAMESPACE, Key, Kind, Name};
    use reconcile_core::meta::{Meta, Timestamp, Uid};
    use reconcile_core::resource::Resource as _;
    use reconcile_core::text::{Message, Reason};
    use reconcile_runtime::audit::InMemoryJournal;
    use reconcile_runtime::effects::EffectResult;
    use reconcile_runtime::machine::Machine as _;
    use reconcile_runtime::outcome::{Outcome, RetryClass};
    use reconcile_runtime::stages::{Action, StepBuffer};

    fn name() -> Name {
        Name::new("muak-dummy0").unwrap()
    }

    fn key() -> Key {
        Key::new(DEFAULT_NAMESPACE, Kind::new("Link"), name())
    }

    fn meta_with(key: Key) -> Meta {
        let mut meta = Meta::new(key, Uid::new(1), Timestamp::new(1));
        assert!(meta.finalizers.insert(FINALIZER));

        meta
    }

    fn meta() -> Meta {
        meta_with(key())
    }

    fn status(ready: bool, admin: bool, mtu: Option<u32>) -> LinkStatus {
        LinkStatus {
            ready,
            admin,
            mtu,
            conditions: Set::default(),
        }
    }

    fn link_with(meta: Meta, up: bool, mtu: Option<u32>, observed: LinkStatus) -> Link {
        Link::new(
            meta,
            LinkSpec {
                kind: LinkKind::Dummy,
                up,
                mtu,
            },
            observed,
        )
    }

    fn link(up: bool, mtu: Option<u32>, observed: LinkStatus) -> Link {
        link_with(meta(), up, mtu, observed)
    }

    fn input_for(
        key: Key,
        link: Option<Link>,
        effect: Option<(EffectId, EffectResult)>,
    ) -> LinkInput {
        LinkInput {
            key,
            link,
            effect,
            timestamp: Timestamp::new(10),
        }
    }

    fn input(link: Link, effect: Option<(EffectId, EffectResult)>) -> LinkInput {
        let key = link.meta().key;
        input_for(key, Some(link), effect)
    }

    fn run(
        machine: &mut LinkMachine,
        input: LinkInput,
    ) -> (Outcome, StepBuffer<LinkSpec, LinkStatus, LinkEffect>) {
        let mut buffer = StepBuffer::new();
        let mut journal = InMemoryJournal::new();
        let outcome = machine
            .step(Instant::now(), input, &mut buffer, &mut journal)
            .unwrap();

        (outcome, buffer)
    }

    fn failure() -> EffectResult {
        EffectResult::Failed {
            reason: Reason::new(strings::IO_ERROR),
            class: RetryClass::Transient,
        }
    }

    #[test]
    fn desired_up_observed_down_emits_set_up() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let observed = status(true, false, Some(1500));

        // ACT
        let (outcome, buffer) = run(&mut machine, input(link(true, Some(1500), observed), None));

        // ASSERT
        assert_eq!(outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(
            buffer.effects().copied().collect::<Vec<_>>(),
            vec![LinkEffect::SetUp { name: name() }]
        );
        let progressing = buffer.conditions().get(Type::PROGRESSING).unwrap();
        assert_eq!(progressing.status, State::True);
        assert_eq!(progressing.reason, Reason::new(strings::SETTING_UP));
        assert_eq!(
            progressing.message,
            Message::new(strings::SETTING_UP_MESSAGE)
        );
        assert_eq!(progressing.observed_generation, meta().generation);
        assert_eq!(progressing.last_transition_time, Timestamp::new(10));
    }

    #[test]
    fn desired_down_observed_up_emits_set_down() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let observed = status(true, true, Some(1500));

        // ACT
        let (outcome, buffer) = run(&mut machine, input(link(false, Some(1500), observed), None));

        // ASSERT
        assert_eq!(outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(
            buffer.effects().copied().collect::<Vec<_>>(),
            vec![LinkEffect::SetDown { name: name() }]
        );
        let progressing = buffer.conditions().get(Type::PROGRESSING).unwrap();
        assert_eq!(progressing.reason, Reason::new(strings::SETTING_DOWN));
    }

    #[test]
    fn mtu_mismatch_emits_set_mtu() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let observed = status(true, true, Some(1500));

        // ACT
        let (outcome, buffer) = run(&mut machine, input(link(true, Some(1400), observed), None));

        // ASSERT
        assert_eq!(outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(
            buffer.effects().copied().collect::<Vec<_>>(),
            vec![LinkEffect::SetMtu {
                name: name(),
                mtu: 1400,
            }]
        );
        let progressing = buffer.conditions().get(Type::PROGRESSING).unwrap();
        assert_eq!(progressing.reason, Reason::new(strings::SETTING_MTU));
    }

    #[test]
    fn missing_link_emits_ensure_dummy() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let observed = status(false, false, None);

        // ACT
        let (outcome, buffer) = run(&mut machine, input(link(true, Some(1500), observed), None));

        // ASSERT
        assert_eq!(outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(
            buffer.effects().copied().collect::<Vec<_>>(),
            vec![LinkEffect::EnsureDummy { name: name() }]
        );
        let progressing = buffer.conditions().get(Type::PROGRESSING).unwrap();
        assert_eq!(progressing.reason, Reason::new(strings::CREATING_LINK));
    }

    #[test]
    fn converged_link_is_ready_and_done() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let observed = status(true, true, Some(1500));

        // ACT
        let (outcome, buffer) = run(&mut machine, input(link(true, Some(1500), observed), None));

        // ASSERT
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(buffer.effects().count(), 0);
        assert_eq!(buffer.actions().count(), 0);
        let ready = buffer.conditions().get(Type::READY).unwrap();
        let progressing = buffer.conditions().get(Type::PROGRESSING).unwrap();
        let degraded = buffer.conditions().get(Type::DEGRADED).unwrap();
        assert_eq!(ready.status, State::True);
        assert_eq!(ready.reason, Reason::new(strings::CONVERGED));
        assert_eq!(progressing.status, State::False);
        assert_eq!(degraded.status, State::False);
        assert_eq!(degraded.reason, Reason::new(strings::CONVERGED));
    }

    #[test]
    fn missing_link_is_done() {
        // ARRANGE
        let mut machine = LinkMachine::new();

        // ACT
        let (outcome, buffer) = run(&mut machine, input_for(key(), None, None));

        // ASSERT
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(buffer.effects().count(), 0);
        assert_eq!(buffer.actions().count(), 0);
    }

    #[test]
    fn effect_failure_degrades_and_retries() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let observed = status(false, false, None);
        let (_outcome, _buffer) = run(
            &mut machine,
            input(link(true, Some(1500), observed.clone()), None),
        );

        // ACT
        let (outcome, buffer) = run(
            &mut machine,
            input(
                link(true, Some(1500), observed),
                Some((EffectId::EnsureDummy, failure())),
            ),
        );

        // ASSERT
        assert_eq!(
            outcome,
            Outcome::Retry {
                class: RetryClass::Transient
            }
        );
        let degraded = buffer.conditions().get(Type::DEGRADED).unwrap();
        assert_eq!(degraded.status, State::True);
        assert_eq!(degraded.reason, Reason::new(strings::IO_ERROR));
        assert_eq!(
            degraded.message,
            Message::new(strings::EFFECT_FAILED_MESSAGE)
        );
    }

    #[test]
    fn mismatched_effect_id_is_ignored() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let observed = status(false, false, None);
        let (_outcome, _buffer) = run(
            &mut machine,
            input(link(true, Some(1500), observed.clone()), None),
        );

        // ACT
        let (outcome, buffer) = run(
            &mut machine,
            input(
                link(true, Some(1500), observed),
                Some((EffectId::SetMtu, failure())),
            ),
        );

        // ASSERT
        assert_eq!(outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert!(buffer.conditions().get(Type::DEGRADED).is_none());
        assert_eq!(
            buffer.effects().copied().collect::<Vec<_>>(),
            vec![LinkEffect::EnsureDummy { name: name() }]
        );
    }

    #[test]
    fn effect_failure_for_another_key_does_not_degrade() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let first = key();
        let second = Key::new(
            DEFAULT_NAMESPACE,
            Kind::new("Link"),
            Name::new("muak-dummy1").unwrap(),
        );
        let observed = status(false, false, None);
        let (_outcome, _buffer) = run(
            &mut machine,
            input_for(first, Some(link(true, Some(1500), observed.clone())), None),
        );

        // ACT
        let (outcome, buffer) = run(
            &mut machine,
            input_for(
                second,
                Some(link(true, Some(1500), observed)),
                Some((EffectId::EnsureDummy, failure())),
            ),
        );

        // ASSERT
        assert_eq!(outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert!(buffer.conditions().get(Type::DEGRADED).is_none());
    }

    #[test]
    fn deletion_emits_delete_then_removes_the_finalizer() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let mut meta = meta();
        meta.deletion_timestamp = Some(Timestamp::new(5));
        let observed = status(true, true, Some(1500));
        let deleting = link_with(meta.clone(), true, Some(1500), observed.clone());

        // ACT
        let (outcome, buffer) = run(&mut machine, input(deleting, None));
        let (finish, finished) = run(
            &mut machine,
            input(
                link_with(meta, true, Some(1500), observed),
                Some((EffectId::Delete, EffectResult::Succeeded)),
            ),
        );

        // ASSERT
        assert_eq!(outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(
            buffer.effects().copied().collect::<Vec<_>>(),
            vec![LinkEffect::Delete { name: name() }]
        );
        let progressing = buffer.conditions().get(Type::PROGRESSING).unwrap();
        assert_eq!(progressing.reason, Reason::new(strings::DELETING));
        assert_eq!(finish, Outcome::Done);
        assert_eq!(
            finished.actions().copied().collect::<Vec<_>>(),
            vec![Action::RemoveFinalizer(FINALIZER)]
        );
    }

    #[test]
    fn missing_finalizer_is_added() {
        // ARRANGE
        let mut machine = LinkMachine::new();
        let bare = Meta::new(
            Key::new(DEFAULT_NAMESPACE, Kind::new("Link"), name()),
            Uid::new(1),
            Timestamp::new(1),
        );
        let observed = status(true, true, Some(1500));

        // ACT
        let (outcome, buffer) = run(
            &mut machine,
            input(link_with(bare, true, Some(1500), observed), None),
        );

        // ASSERT
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(
            buffer.actions().copied().collect::<Vec<_>>(),
            vec![Action::AddFinalizer(FINALIZER)]
        );
    }

    #[test]
    fn emitted_reasons_and_messages_are_static_texts() {
        // ARRANGE
        let mut failed = LinkMachine::new();
        let (_outcome, _buffer) = run(
            &mut failed,
            input(link(true, Some(1500), status(false, false, None)), None),
        );
        let mut deleting_meta = meta();
        deleting_meta.deletion_timestamp = Some(Timestamp::new(5));
        let scenarios = vec![
            (
                LinkMachine::new(),
                input(link(true, Some(1500), status(false, false, None)), None),
            ),
            (
                LinkMachine::new(),
                input(link(true, Some(1400), status(true, true, Some(1500))), None),
            ),
            (
                LinkMachine::new(),
                input(
                    link(true, Some(1500), status(true, false, Some(1500))),
                    None,
                ),
            ),
            (
                LinkMachine::new(),
                input(
                    link(false, Some(1500), status(true, true, Some(1500))),
                    None,
                ),
            ),
            (
                LinkMachine::new(),
                input(link(true, Some(1500), status(true, true, Some(1500))), None),
            ),
            (
                failed,
                input(
                    link(true, Some(1500), status(false, false, None)),
                    Some((EffectId::EnsureDummy, failure())),
                ),
            ),
            (
                LinkMachine::new(),
                input(
                    link_with(
                        deleting_meta,
                        true,
                        Some(1500),
                        status(true, true, Some(1500)),
                    ),
                    None,
                ),
            ),
        ];

        // ACT
        let mut emitted = Vec::new();
        for (mut machine, input) in scenarios {
            let (_outcome, buffer) = run(&mut machine, input);
            emitted.extend(buffer.conditions().iter().copied());
        }

        // ASSERT
        assert_ne!(emitted, Vec::<Condition>::new());
        for condition in &emitted {
            assert!(TEXTS.contains(&condition.message.as_str()));
            assert!(TEXTS.contains(&condition.reason.as_str()));
        }
    }
}
