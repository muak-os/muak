//! Behaviour tests for the runtime vocabulary.

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::convert::Infallible;
    use core::sync::atomic::{AtomicBool, Ordering};
    use core::time::Duration;
    use std::time::Instant;

    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::key::{Key, Kind, Name, Namespace};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::spec::Conditioned;
    use reconcile_core::text::{Message, Reason};
    use reconcile_runtime::audit::{InMemoryJournal, JournalEntry, JournalSink, ReconcileId};
    use reconcile_runtime::clock::Clock;
    use reconcile_runtime::definitions::{Concurrency, ControllerDefinition, RateLimiterConfig};
    use reconcile_runtime::effects::{AnyEffect, EffectResult, EffectSummary, Executor};
    use reconcile_runtime::machine::Machine;
    use reconcile_runtime::observer::ObservationBatch;
    use reconcile_runtime::outcome::{Outcome, ReconcileError, ReconcileReport, RetryClass};
    use reconcile_runtime::stages::{
        ACTION_CAPACITY, Action, ActionSummary, EFFECT_CAPACITY, StepBuffer,
    };
    use reconcile_runtime::stop::Stop as _;

    #[derive(Clone, Default, PartialEq, Eq)]
    struct TestSpec;

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct TestStatus {
        conditions: Set,
    }

    impl Conditioned for TestStatus {
        fn conditions(&self) -> &Set {
            &self.conditions
        }

        fn conditions_mut(&mut self) -> &mut Set {
            &mut self.conditions
        }
    }

    struct TestEffect;

    impl AnyEffect for TestEffect {
        fn summary(&self) -> EffectSummary {
            EffectSummary { kind: "test" }
        }
    }

    #[derive(Default)]
    struct TestMachine {
        emitted: bool,
    }

    impl Machine for TestMachine {
        type Spec = TestSpec;
        type Status = TestStatus;
        type Input<'a> = EffectResult;
        type Effect = TestEffect;
        type Error = Infallible;

        fn step(
            &mut self,
            _now: Instant,
            input: EffectResult,
            out: &mut StepBuffer<Self::Spec, Self::Status, Self::Effect>,
            _journal: &mut impl JournalSink,
        ) -> Result<Outcome, Self::Error> {
            Ok(advance(self, input, out))
        }

        fn next_wake(&self, _now: Instant) -> Option<Instant> {
            None
        }
    }

    #[derive(Default)]
    struct TestExecutor;

    impl Executor for TestExecutor {
        fn execute(&mut self, _effect: &dyn AnyEffect) -> EffectResult {
            EffectResult::Succeeded
        }
    }

    struct TestClock {
        now: Cell<Instant>,
        timestamp: Cell<u64>,
    }

    impl Clock for TestClock {
        fn now(&self) -> Instant {
            self.now.get()
        }

        fn timestamp(&self) -> Timestamp {
            Timestamp::new(self.timestamp.get())
        }

        fn sleep(&self, duration: Duration) {
            let current = self.now.get();
            self.now
                .set(current.checked_add(duration).unwrap_or(current));
            let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
            self.timestamp
                .set(self.timestamp.get().saturating_add(millis));
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct Observation {
        value: u32,
    }

    fn advance(
        machine: &mut TestMachine,
        input: EffectResult,
        out: &mut StepBuffer<TestSpec, TestStatus, TestEffect>,
    ) -> Outcome {
        if machine.emitted && matches!(input, EffectResult::Succeeded) {
            assert!(out.set_condition(condition(Type::READY)));
            out.set_status(TestStatus::default());
            return Outcome::Done;
        }
        assert!(out.push_effect(TestEffect));
        machine.emitted = true;
        Outcome::Requeue {
            after: Duration::from_millis(1),
        }
    }

    fn condition(type_: Type) -> Condition {
        Condition {
            type_,
            status: State::True,
            reason: Reason::new("Ready"),
            message: Message::new("observed"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(1),
        }
    }

    fn transition_of(buffer: &StepBuffer<TestSpec, TestStatus, TestEffect>) -> Option<u64> {
        buffer
            .conditions()
            .get(Type::READY)
            .map(|condition| condition.last_transition_time.get())
    }

    fn test_key() -> Key {
        Key::new(
            Namespace::new("default"),
            Kind::new("Link"),
            Name::new("eth0").unwrap(),
        )
    }

    fn journal_entry<'a>(
        id: u64,
        outcome: Outcome,
        actions: &'a [ActionSummary],
        effects: &'a [EffectSummary],
    ) -> JournalEntry<'a> {
        JournalEntry {
            reconcile_id: ReconcileId::new(id),
            controller: "link",
            key: test_key(),
            generation: Generation::new(2),
            observed_generation: Generation::new(1),
            outcome,
            duration: Duration::from_millis(3),
            actions,
            effects,
        }
    }

    #[test]
    fn actions_fill_to_capacity_then_reject() {
        // ARRANGE
        let mut buffer = StepBuffer::<TestSpec, TestStatus, TestEffect>::new();

        // ACT
        for _ in 0..ACTION_CAPACITY {
            assert!(buffer.push_action(Action::AddFinalizer("muak.dev/f")));
        }
        let overflow = buffer.push_action(Action::AddFinalizer("muak.dev/f"));

        // ASSERT
        assert_eq!(buffer.actions().count(), ACTION_CAPACITY);
        assert!(!overflow);
    }

    #[test]
    fn status_is_set_then_taken() {
        // ARRANGE
        let mut buffer = StepBuffer::<TestSpec, u8, TestEffect>::new();
        let initial = buffer.status().copied();

        // ACT
        buffer.set_status(7_u8);
        let buffered = buffer.status().copied();
        buffer.set_status(9_u8);
        let replaced = buffer.status().copied();
        let taken = buffer.take_status();
        let after_take = buffer.status().copied();

        // ASSERT
        assert_eq!(initial, None);
        assert_eq!(buffered, Some(7_u8));
        assert_eq!(replaced, Some(9_u8));
        assert_eq!(taken, Some(9_u8));
        assert_eq!(after_take, None);
    }

    #[test]
    fn condition_transition_time_survives_reason_change() {
        // ARRANGE
        let mut buffer = StepBuffer::<TestSpec, TestStatus, TestEffect>::new();
        let mut first = condition(Type::READY);
        first.last_transition_time = Timestamp::new(100);
        let mut same_state = condition(Type::READY);
        same_state.reason = Reason::new("StillReady");
        same_state.last_transition_time = Timestamp::new(200);
        let mut flipped = condition(Type::READY);
        flipped.status = State::False;
        flipped.last_transition_time = Timestamp::new(300);

        // ACT
        assert!(buffer.set_condition(first));
        let initial = transition_of(&buffer);
        assert!(buffer.set_condition(same_state));
        let after_same_state = transition_of(&buffer);
        assert!(buffer.set_condition(flipped));
        let after_flip = transition_of(&buffer);

        // ASSERT
        assert_eq!(initial, Some(100));
        assert_eq!(after_same_state, Some(100));
        assert_eq!(after_flip, Some(300));
    }

    #[test]
    fn conditions_fill_to_capacity_then_reject() {
        // ARRANGE
        let names = ["A", "B", "C", "D", "E", "F", "G", "H"];
        let mut buffer = StepBuffer::<TestSpec, TestStatus, TestEffect>::new();

        // ACT
        for name in names {
            assert!(buffer.set_condition(condition(Type::new(name))));
        }
        let overflow = buffer.set_condition(condition(Type::new("I")));

        // ASSERT
        assert_eq!(buffer.conditions().len(), Set::CAPACITY);
        assert!(!overflow);
    }

    #[test]
    fn effects_fill_to_capacity_then_reject() {
        // ARRANGE
        let mut buffer = StepBuffer::<TestSpec, TestStatus, u8>::new();

        // ACT
        for effect in 0..EFFECT_CAPACITY {
            assert!(buffer.push_effect(u8::try_from(effect).unwrap()));
        }
        let overflow = buffer.push_effect(0_u8);

        // ASSERT
        assert_eq!(buffer.effects().count(), EFFECT_CAPACITY);
        assert!(!overflow);
    }

    #[test]
    fn action_summary_names_the_action() {
        // ARRANGE
        let add = Action::AddFinalizer("muak.dev/f");
        let remove = Action::RemoveFinalizer("muak.dev/f");

        // ACT
        let add_summary = ActionSummary::from(add);
        let remove_summary = ActionSummary::from(remove);

        // ASSERT
        assert_eq!(
            add_summary,
            ActionSummary {
                action: "add-finalizer",
                value: "muak.dev/f"
            }
        );
        assert_eq!(
            remove_summary,
            ActionSummary {
                action: "remove-finalizer",
                value: "muak.dev/f"
            }
        );
    }

    #[test]
    fn machine_emits_an_effect_and_consumes_its_result() {
        // ARRANGE
        let mut machine = TestMachine::default();
        let mut journal = InMemoryJournal::new();
        let now = Instant::now();
        let wake = machine.next_wake(now);
        let mut first = StepBuffer::<TestSpec, TestStatus, TestEffect>::new();
        let mut executor = TestExecutor;

        // ACT
        let first_outcome = machine
            .step(now, EffectResult::Succeeded, &mut first, &mut journal)
            .unwrap();
        let effect = first.effects().next().unwrap();
        let summary = effect.summary();
        let result = executor.execute(effect);
        let mut second = StepBuffer::<TestSpec, TestStatus, TestEffect>::new();
        let second_outcome = machine
            .step(now, result, &mut second, &mut journal)
            .unwrap();

        // ASSERT
        assert_eq!(
            first_outcome,
            Outcome::Requeue {
                after: Duration::from_millis(1)
            }
        );
        assert_eq!(summary.kind, "test");
        assert!(wake.is_none());
        assert_eq!(second_outcome, Outcome::Done);
        assert_eq!(second.conditions().len(), 1);
        assert_eq!(
            second.status().map(|status| status.conditions().len()),
            Some(0)
        );
    }

    #[test]
    fn journal_records_owned_entries_and_clones_share_state() {
        // ARRANGE
        let mut journal = InMemoryJournal::new();
        let actions = [ActionSummary {
            action: "add-finalizer",
            value: "muak.dev/f",
        }];
        let effects = [EffectSummary { kind: "test" }];
        let entry = journal_entry(7, Outcome::Done, &actions, &effects);
        let other = journal_entry(
            8,
            Outcome::Retry {
                class: RetryClass::Transient,
            },
            &[],
            &[],
        );
        let mut shared = journal.clone();

        // ACT
        journal.record(entry);
        let records = journal.records();
        let last = journal.last();
        shared.record(other);
        let shared_len = journal.len();

        // ASSERT
        assert_eq!(records.len(), 1);
        assert_eq!(records.first().unwrap().reconcile_id, ReconcileId::new(7));
        assert_eq!(records.first().unwrap().actions, actions.to_vec());
        assert_eq!(last.unwrap().effects, effects.to_vec());
        assert_eq!(shared_len, 2);
        assert!(!journal.is_empty());
    }

    #[test]
    fn observation_batch_round_trips_typed_items() {
        // ARRANGE
        let mut batch = ObservationBatch::new();

        // ACT
        batch.push(Observation { value: 9 });
        batch.push(42_u8);
        batch.push("static");
        let observations: Vec<u32> = batch.iter::<Observation>().map(|item| item.value).collect();
        let bytes: Vec<u8> = batch.iter::<u8>().copied().collect();
        let missing = batch.iter::<u32>().count();

        // ASSERT
        assert_eq!(batch.len(), 3);
        assert!(!batch.is_empty());
        assert_eq!(observations, vec![9]);
        assert_eq!(bytes, vec![42_u8]);
        assert_eq!(missing, 0);
    }

    #[test]
    fn rate_limiter_and_concurrency_have_documented_defaults() {
        // ARRANGE
        let limiter = RateLimiterConfig::default();
        let queue_limiter = reconcile_queue::jobs::WorkQueueConfig::default();
        let concurrency = Concurrency::default();
        let definition = ControllerDefinition {
            name: "link",
            group: "network.muak.dev",
            inputs: &[],
            outputs: &[],
            owns: &[],
            concurrency,
            rate_limiter: limiter,
            sync_timeout: Duration::from_secs(1),
        };

        // ACT
        let retries = definition.rate_limiter.max_retries;

        // ASSERT
        assert_eq!(limiter.base, Duration::from_millis(5));
        assert_eq!(limiter.cap, Duration::from_secs(1000));
        assert_eq!(retries, 15);
        assert_eq!(retries, queue_limiter.max_retries);
        assert_eq!(concurrency, Concurrency::Serial);
        assert_ne!(concurrency, Concurrency::Parallel(2));
        assert_eq!(definition.name, "link");
    }

    #[test]
    fn reconcile_id_wraps_and_defaults_to_zero() {
        // ARRANGE
        let id = ReconcileId::new(42);
        let default = ReconcileId::default();

        // ACT
        let value = id.get();
        let default_value = default.get();

        // ASSERT
        assert_eq!(value, 42);
        assert_eq!(default_value, 0);
    }

    #[test]
    fn outcomes_and_retry_classes_compare_by_value() {
        // ARRANGE
        let retry = Outcome::Retry {
            class: RetryClass::Transient,
        };
        let report = ReconcileReport::from(retry);
        let error = ReconcileError::new(Reason::new("Failed"));
        let failure = EffectResult::Failed {
            reason: Reason::new("boom"),
            class: RetryClass::Transient,
        };

        // ACT
        let same = report.outcome == retry;
        let failure_reason = match failure {
            EffectResult::Failed { reason, .. } => reason,
            EffectResult::Succeeded => Reason::new("none"),
        };
        let failure_class = match failure {
            EffectResult::Failed { class, .. } => class,
            EffectResult::Succeeded => RetryClass::Permanent,
        };
        let different = Outcome::Done != retry;
        let terminal = Outcome::Terminal {
            reason: Reason::new("Failed"),
        };
        let blocked = Outcome::Blocked {
            until: Instant::now(),
            reason: Reason::new("Waiting"),
        };

        // ASSERT
        assert!(same);
        assert!(different);
        assert_ne!(RetryClass::Transient, RetryClass::Permanent);
        assert_eq!(error.reason, Reason::new("Failed"));
        assert_eq!(failure_reason, Reason::new("boom"));
        assert_eq!(failure_class, RetryClass::Transient);
        assert_ne!(terminal, blocked);
        assert_eq!(report.actions, Vec::<ActionSummary>::new());
        assert_eq!(report.effects, Vec::<EffectSummary>::new());
    }

    #[test]
    fn atomic_bool_reports_stop_state() {
        // ARRANGE
        let stop = AtomicBool::new(false);

        // ACT
        let before = stop.stopped();
        stop.store(true, Ordering::Relaxed);
        let after = stop.stopped();

        // ASSERT
        assert!(!before);
        assert!(after);
    }

    #[test]
    fn clock_advances_instant_and_timestamp() {
        // ARRANGE
        let start = Instant::now();
        let clock = TestClock {
            now: Cell::new(start),
            timestamp: Cell::new(10),
        };

        // ACT
        let before_instant = clock.now();
        let before_timestamp = clock.timestamp();
        clock.sleep(Duration::from_millis(25));
        let after_instant = clock.now();
        let after_timestamp = clock.timestamp();

        // ASSERT
        assert_eq!(before_instant, start);
        assert_eq!(after_instant, start + Duration::from_millis(25));
        assert_eq!(before_timestamp, Timestamp::new(10));
        assert_eq!(after_timestamp, Timestamp::new(35));
    }
}
