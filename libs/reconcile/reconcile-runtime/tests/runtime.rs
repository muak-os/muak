//! Behaviour tests for the controller runtime and driver.

extern crate alloc;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::any::{Any, TypeId};
    use core::cell::Cell;
    use core::sync::atomic::{AtomicBool, Ordering};
    use core::time::Duration;
    use std::sync::Mutex;
    use std::time::Instant;

    use reconcile_core::any::Factory;
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::definition::{Definition, ValidationContext, ValidationError};
    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{ApiVersion, Key, Kind, Name};
    use reconcile_core::meta::{Generation, Meta, Timestamp};
    use reconcile_core::registry::Registry;
    use reconcile_core::resource::Resource;
    use reconcile_core::spec::Conditioned;
    use reconcile_core::text::{FieldPath, Message, Reason};
    use reconcile_runtime::audit::{InMemoryJournal, JournalEntry, JournalSink};
    use reconcile_runtime::clock::Clock;
    use reconcile_runtime::definitions::{Concurrency, ControllerDefinition, RateLimiterConfig};
    use reconcile_runtime::effects::{AnyEffect, EffectResult, EffectSummary, Executor};
    use reconcile_runtime::engine::ControllerRuntime;
    use reconcile_runtime::engine::driver::Driver;
    use reconcile_runtime::handles::{ControllerHandle, ReconcileContext};
    use reconcile_runtime::machine::Machine;
    use reconcile_runtime::observer::{ObservationBatch, Observer};
    use reconcile_runtime::outcome::{Outcome, ReconcileError, ReconcileReport, RetryClass};
    use reconcile_runtime::stages::{Action, ActionSummary, StepBuffer};
    use reconcile_runtime::stop::Stop;
    use reconcile_store::document::Document;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{Precondition, Store as _};
    use reconcile_store::updates::StatusUpdate;

    const API_VERSION: ApiVersion = ApiVersion::new("muak.dev/v1");
    const KIND: Kind = Kind::new("Test");

    static CONTROLLER: ControllerDefinition = ControllerDefinition {
        name: "test",
        group: "muak.dev",
        inputs: &INPUTS,
        outputs: &[],
        owns: &[],
        concurrency: Concurrency::Serial,
        rate_limiter: RateLimiterConfig {
            base: Duration::from_millis(5),
            cap: Duration::from_secs(1000),
            max_retries: 15,
        },
        sync_timeout: Duration::from_millis(100),
    };
    static SECOND_CONTROLLER: ControllerDefinition = ControllerDefinition {
        name: "test-two",
        group: "muak.dev",
        inputs: &INPUTS,
        outputs: &[],
        owns: &[],
        concurrency: Concurrency::Serial,
        rate_limiter: RateLimiterConfig {
            base: Duration::from_millis(5),
            cap: Duration::from_secs(1000),
            max_retries: 15,
        },
        sync_timeout: Duration::from_millis(100),
    };
    static LIMITED_CONTROLLER: ControllerDefinition = ControllerDefinition {
        name: "limited",
        group: "muak.dev",
        inputs: &INPUTS,
        outputs: &[],
        owns: &[],
        concurrency: Concurrency::Serial,
        rate_limiter: RateLimiterConfig {
            base: Duration::from_millis(5),
            cap: Duration::from_secs(1000),
            max_retries: 1,
        },
        sync_timeout: Duration::from_millis(100),
    };
    static PARALLEL_CONTROLLER: ControllerDefinition = ControllerDefinition {
        name: "parallel",
        group: "muak.dev",
        inputs: &INPUTS,
        outputs: &[],
        owns: &[],
        concurrency: Concurrency::Parallel(2),
        rate_limiter: RateLimiterConfig {
            base: Duration::from_millis(5),
            cap: Duration::from_secs(1000),
            max_retries: 15,
        },
        sync_timeout: Duration::from_millis(100),
    };
    static DEFINITION: Definition = Definition {
        api_version: API_VERSION,
        kind: KIND,
        plural: "tests",
        singular: "test",
        short_names: &[],
        spec_type: TypeId::of::<TestSpec>(),
        status_type: TypeId::of::<TestStatus>(),
        make: <TestResource as Factory>::make,
        set_spec: <TestResource as Factory>::set_spec,
        set_status: <TestResource as Factory>::set_status,
        validate: accept,
        print_columns: &[],
        status: true,
        deprecated: false,
    };
    static DEFINITIONS: [Definition; 1] = [DEFINITION];
    static INPUTS: [Kind; 1] = [KIND];

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct TestSpec {
        value: u32,
    }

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

    #[derive(Clone, Copy, Debug)]
    struct TestEffect;

    impl AnyEffect for TestEffect {
        fn summary(&self) -> EffectSummary {
            EffectSummary { kind: "test" }
        }
    }

    #[derive(Clone, Debug)]
    struct TestResource {
        meta: Meta,
        spec: TestSpec,
        status: TestStatus,
    }

    impl Resource for TestResource {
        const KIND: Kind = KIND;

        type Spec = TestSpec;
        type Status = TestStatus;

        fn meta(&self) -> &Meta {
            &self.meta
        }

        fn meta_mut(&mut self) -> &mut Meta {
            &mut self.meta
        }

        fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
            Self { meta, spec, status }
        }

        fn spec(&self) -> &Self::Spec {
            &self.spec
        }

        fn spec_mut(&mut self) -> &mut Self::Spec {
            &mut self.spec
        }

        fn status(&self) -> &Self::Status {
            &self.status
        }

        fn status_mut(&mut self) -> &mut Self::Status {
            &mut self.status
        }
    }

    impl_any_resource!(TestResource);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Behavior {
        Blocked,
        EffectThenDone,
        Panic,
        PermanentRetry,
        Requeue,
        Retry,
        Terminal,
    }

    struct TestMachine {
        behavior: Behavior,
        emitted: bool,
        status_written: bool,
        stale_wake: bool,
        saw_success: Arc<AtomicBool>,
    }

    impl TestMachine {
        fn new(behavior: Behavior) -> Self {
            Self {
                behavior,
                emitted: false,
                status_written: false,
                stale_wake: false,
                saw_success: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    impl Machine for TestMachine {
        type Effect = TestEffect;
        type Error = Reason;
        type Input<'a> = EffectResult;
        type Spec = TestSpec;
        type Status = TestStatus;

        fn step(
            &mut self,
            now: Instant,
            input: EffectResult,
            out: &mut StepBuffer<Self::Spec, Self::Status, Self::Effect>,
            _journal: &mut impl JournalSink,
        ) -> Result<Outcome, Self::Error> {
            Ok(advance_machine(self, now, input, out))
        }

        fn next_wake(&self, now: Instant) -> Option<Instant> {
            now.checked_sub(Duration::from_secs(1))
                .filter(|_wake| self.stale_wake)
        }
    }

    struct TestController {
        definition: &'static ControllerDefinition,
        machine: TestMachine,
        last_effect: EffectResult,
    }

    impl TestController {
        fn new(machine: TestMachine) -> Self {
            Self::with_definition(machine, &CONTROLLER)
        }

        fn with_definition(
            machine: TestMachine,
            definition: &'static ControllerDefinition,
        ) -> Self {
            Self {
                definition,
                machine,
                last_effect: EffectResult::Failed {
                    reason: Reason::new("Initial"),
                    class: RetryClass::Transient,
                },
            }
        }
    }

    impl ControllerHandle for TestController {
        fn definition(&self) -> &ControllerDefinition {
            self.definition
        }

        fn next_wake(&self, now: Instant) -> Option<Instant> {
            self.machine.next_wake(now)
        }

        fn reconcile(
            &mut self,
            ctx: &mut ReconcileContext<'_>,
            key: &Key,
        ) -> Result<ReconcileReport, ReconcileError> {
            reconcile_controller(self, ctx, key)
        }
    }

    struct ForwardJournal<'a> {
        sink: &'a mut dyn JournalSink,
    }

    impl JournalSink for ForwardJournal<'_> {
        fn record(&mut self, entry: JournalEntry<'_>) {
            self.sink.record(entry);
        }
    }

    struct TestExecutor {
        effects: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Executor for TestExecutor {
        fn execute(&mut self, effect: &dyn AnyEffect) -> EffectResult {
            self.effects.lock().unwrap().push(effect.summary().kind);
            EffectResult::Succeeded
        }
    }

    struct TestObserver;

    impl Observer for TestObserver {
        fn next_wake(&self, _now: Instant) -> Option<Instant> {
            None
        }

        fn observe(&mut self, _now: Instant) -> ObservationBatch {
            ObservationBatch::default()
        }
    }

    struct TestClock {
        now: Cell<Instant>,
        timestamp: Cell<u64>,
    }

    impl TestClock {
        fn new() -> Self {
            Self {
                now: Cell::new(Instant::now()),
                timestamp: Cell::new(0),
            }
        }

        fn advance(&self, duration: Duration) {
            let current = self.now.get();
            self.now
                .set(current.checked_add(duration).unwrap_or(current));
            let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
            self.timestamp
                .set(self.timestamp.get().saturating_add(millis));
        }
    }

    impl Clock for TestClock {
        fn now(&self) -> Instant {
            self.now.get()
        }

        fn sleep(&self, duration: Duration) {
            self.advance(duration);
        }

        fn timestamp(&self) -> Timestamp {
            Timestamp::new(self.timestamp.get())
        }
    }

    struct CountingStop {
        remaining: Cell<u32>,
    }

    impl Stop for CountingStop {
        fn stopped(&self) -> bool {
            count_down(self)
        }
    }

    struct Harness {
        driver: Driver,
        journal: InMemoryJournal,
        clock: TestClock,
        effects: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Harness {
        fn new(machine: TestMachine, names: &[&str]) -> Self {
            Self::with_controllers(names, vec![Box::new(TestController::new(machine))])
        }

        fn with_definition(
            machine: TestMachine,
            names: &[&str],
            definition: &'static ControllerDefinition,
        ) -> Self {
            Self::with_controllers(
                names,
                vec![Box::new(TestController::with_definition(
                    machine, definition,
                ))],
            )
        }

        fn with_controllers(names: &[&str], controllers: Vec<Box<dyn ControllerHandle>>) -> Self {
            let mut store = MemoryStore::new(registry());
            store.apply(&documents(names), Timestamp::new(0)).unwrap();

            let effects = Arc::new(Mutex::new(Vec::new()));
            let journal = InMemoryJournal::new();
            let executor = TestExecutor {
                effects: Arc::clone(&effects),
            };
            let mut runtime = ControllerRuntime::new(
                Box::new(store),
                registry(),
                Box::new(executor),
                Box::new(TestObserver),
                Box::new(journal.clone()),
            );
            register_all(&mut runtime, controllers);

            Self {
                driver: Driver::new(runtime),
                journal,
                clock: TestClock::new(),
                effects,
            }
        }
    }

    fn register_all(runtime: &mut ControllerRuntime, controllers: Vec<Box<dyn ControllerHandle>>) {
        for controller in controllers {
            runtime.register(controller);
        }
    }

    fn accept(spec: &dyn Any, _context: &ValidationContext) -> Result<(), ValidationError> {
        if spec.downcast_ref::<TestSpec>().is_some() {
            return Ok(());
        }

        Err(ValidationError::new(
            FieldPath::new("spec"),
            Reason::new("TypeMismatch"),
        ))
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

    fn registry() -> Registry {
        Registry::new(&DEFINITIONS)
    }

    fn advance_machine(
        machine: &mut TestMachine,
        now: Instant,
        input: EffectResult,
        out: &mut StepBuffer<TestSpec, TestStatus, TestEffect>,
    ) -> Outcome {
        if matches!(input, EffectResult::Succeeded) {
            machine.saw_success.store(true, Ordering::Relaxed);
        }
        match machine.behavior {
            Behavior::Blocked => blocked_once(machine, now),
            Behavior::EffectThenDone => effect_then_done(machine, input, out),
            Behavior::PermanentRetry => Outcome::Retry {
                class: RetryClass::Permanent,
            },
            Behavior::Requeue => Outcome::Requeue {
                after: Duration::from_millis(10),
            },
            Behavior::Retry => Outcome::Retry {
                class: RetryClass::Transient,
            },
            Behavior::Terminal => Outcome::Terminal {
                reason: Reason::new("Terminal"),
            },
            Behavior::Panic => panic!("controller panicked"),
        }
    }

    fn blocked_once(machine: &mut TestMachine, now: Instant) -> Outcome {
        if machine.emitted {
            return Outcome::Done;
        }
        machine.emitted = true;
        Outcome::Blocked {
            until: now.checked_add(Duration::from_millis(10)).unwrap(),
            reason: Reason::new("Blocked"),
        }
    }

    fn effect_then_done(
        machine: &mut TestMachine,
        input: EffectResult,
        out: &mut StepBuffer<TestSpec, TestStatus, TestEffect>,
    ) -> Outcome {
        if machine.status_written {
            return Outcome::Done;
        }
        if machine.emitted && matches!(input, EffectResult::Succeeded) {
            assert!(out.set_condition(condition(Type::READY)));
            out.set_status(TestStatus::default());
            machine.status_written = true;
            return Outcome::Done;
        }
        assert!(out.push_effect(TestEffect));
        machine.emitted = true;
        Outcome::Requeue {
            after: Duration::from_millis(10),
        }
    }

    fn reconcile_controller(
        controller: &mut TestController,
        ctx: &mut ReconcileContext<'_>,
        key: &Key,
    ) -> Result<ReconcileReport, ReconcileError> {
        let mut buffer = StepBuffer::<TestSpec, TestStatus, TestEffect>::new();
        let mut journal = ForwardJournal {
            sink: &mut *ctx.journal,
        };
        let outcome = controller
            .machine
            .step(ctx.now, controller.last_effect, &mut buffer, &mut journal)
            .map_err(ReconcileError::new)?;
        apply_status(ctx, key, &buffer)?;
        apply_actions(ctx, key, &buffer)?;
        let effects = execute_effects(controller, ctx, &buffer);
        let actions = buffer
            .actions()
            .map(|action| ActionSummary::from(*action))
            .collect();

        Ok(ReconcileReport {
            outcome,
            actions,
            effects,
        })
    }

    fn apply_status(
        ctx: &mut ReconcileContext<'_>,
        key: &Key,
        buffer: &StepBuffer<TestSpec, TestStatus, TestEffect>,
    ) -> Result<(), ReconcileError> {
        let Some(status) = buffer.status() else {
            return Ok(());
        };
        let generation = ctx
            .store
            .get(key)
            .ok()
            .flatten()
            .map_or_default(|view| view.meta().generation);
        let mut status = status.clone();
        for condition in buffer.conditions().iter() {
            let _inserted = status
                .conditions_mut()
                .set(*condition, condition.last_transition_time);
        }
        ctx.store
            .update_status(
                key,
                StatusUpdate::new(generation, status),
                Precondition::default(),
                ctx.timestamp,
            )
            .map(|_version| ())
            .map_err(|_error| ReconcileError::new(Reason::new("Status")))
    }

    fn apply_actions(
        ctx: &mut ReconcileContext<'_>,
        key: &Key,
        buffer: &StepBuffer<TestSpec, TestStatus, TestEffect>,
    ) -> Result<(), ReconcileError> {
        for action in buffer.actions() {
            apply_action(ctx, key, *action)?;
        }

        Ok(())
    }

    fn apply_action(
        ctx: &mut ReconcileContext<'_>,
        key: &Key,
        action: Action,
    ) -> Result<(), ReconcileError> {
        match action {
            Action::AddFinalizer(name) => ctx
                .store
                .add_finalizer(key, name, Precondition::default(), ctx.timestamp)
                .map(|_version| ())
                .map_err(|_error| ReconcileError::new(Reason::new("Finalizer"))),
            Action::RemoveFinalizer(name) => ctx
                .store
                .remove_finalizer(key, name, Precondition::default(), ctx.timestamp)
                .map(|_version| ())
                .map_err(|_error| ReconcileError::new(Reason::new("Finalizer"))),
        }
    }

    fn execute_effects(
        controller: &mut TestController,
        ctx: &mut ReconcileContext<'_>,
        buffer: &StepBuffer<TestSpec, TestStatus, TestEffect>,
    ) -> Vec<EffectSummary> {
        let mut effects = Vec::new();
        for effect in buffer.effects() {
            effects.push(effect.summary());
            controller.last_effect = ctx.executor.execute(effect);
        }

        effects
    }

    fn count_down(stop: &CountingStop) -> bool {
        let remaining = stop.remaining.get();
        if remaining == 0 {
            return true;
        }
        stop.remaining.set(remaining.saturating_sub(1));

        false
    }

    fn documents(names: &[&str]) -> Vec<Document> {
        let mut documents = Vec::new();
        for name in names {
            documents.push(Document::new(
                API_VERSION,
                KIND,
                Name::new(name).unwrap(),
                TestSpec { value: 1 },
            ));
        }

        documents
    }

    #[test]
    fn one_controller_one_resource_one_effect() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::EffectThenDone), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let first = harness.driver.tick(&harness.clock).unwrap();
        let effects = harness.effects.lock().unwrap().len();
        let first_outcome = harness.journal.last().unwrap().outcome;
        let same_time = harness.driver.tick(&harness.clock).unwrap();
        harness.clock.advance(Duration::from_millis(10));
        let second = harness.driver.tick(&harness.clock).unwrap();
        let last_outcome = harness.journal.last().unwrap().outcome;
        let modified = harness.driver.tick(&harness.clock).unwrap();
        let converged = harness.driver.tick(&harness.clock).unwrap();
        let drained = harness.driver.runtime().is_drained();

        // ASSERT
        assert!(first);
        assert_eq!(effects, 1);
        assert_eq!(
            first_outcome,
            Outcome::Requeue {
                after: Duration::from_millis(10)
            }
        );
        assert!(!same_time);
        assert!(second);
        assert_eq!(last_outcome, Outcome::Done);
        assert!(modified);
        assert!(!converged);
        assert!(drained);
    }

    #[test]
    fn effect_result_feeds_back() {
        // ARRANGE
        let machine = TestMachine::new(Behavior::EffectThenDone);
        let saw_success = Arc::clone(&machine.saw_success);
        let mut harness = Harness::new(machine, &["a"]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        harness.driver.tick(&harness.clock).unwrap();
        let before = saw_success.load(Ordering::Relaxed);
        harness.clock.advance(Duration::from_millis(10));
        harness.driver.tick(&harness.clock).unwrap();
        let after = saw_success.load(Ordering::Relaxed);

        // ASSERT
        assert!(!before);
        assert!(after);
    }

    #[test]
    fn requeue_calls_add_after() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Requeue), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        harness.driver.tick(&harness.clock).unwrap();
        let now = harness.clock.now();
        let wake = harness.driver.runtime().next_wake(now);

        // ASSERT
        assert_eq!(
            wake,
            Some(now.checked_add(Duration::from_millis(10)).unwrap())
        );
    }

    #[test]
    fn retry_calls_add_rate_limited() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Retry), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        harness.driver.tick(&harness.clock).unwrap();
        let now = harness.clock.now();
        let wake = harness.driver.runtime().next_wake(now);

        // ASSERT
        assert_eq!(
            wake,
            Some(now.checked_add(Duration::from_millis(5)).unwrap())
        );
    }

    #[test]
    fn terminal_does_not_requeue() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Terminal), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let first = harness.driver.tick(&harness.clock).unwrap();
        let wake = harness.driver.runtime().next_wake(harness.clock.now());
        let second = harness.driver.tick(&harness.clock).unwrap();

        // ASSERT
        assert!(first);
        assert_eq!(wake, None);
        assert!(!second);
        assert_eq!(harness.journal.len(), 1);
    }

    #[test]
    fn panic_is_caught_and_recorded() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Panic), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let ticked = harness.driver.tick(&harness.clock).unwrap();
        let outcome = harness.journal.last().unwrap().outcome;

        // ASSERT
        assert!(ticked);
        assert_eq!(
            outcome,
            Outcome::Terminal {
                reason: Reason::new("Panic")
            }
        );
    }

    #[test]
    fn shutdown_drains_in_flight() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Requeue), &["a", "b"]);
        harness.driver.sync(&harness.clock).unwrap();
        let deadline = harness
            .clock
            .now()
            .checked_add(Duration::from_secs(1))
            .unwrap();

        // ACT
        let result = harness.driver.shutdown(&harness.clock, deadline);
        let drained = harness.driver.runtime().is_drained();
        let keys: Vec<Name> = harness
            .journal
            .records()
            .iter()
            .map(|entry| entry.key.name)
            .collect();

        // ASSERT
        result.unwrap();
        assert!(drained);
        assert_eq!(keys, [Name::new("a").unwrap(), Name::new("b").unwrap()]);
    }

    #[test]
    fn shutdown_drops_requeues() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Requeue), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();
        let deadline = harness
            .clock
            .now()
            .checked_add(Duration::from_secs(1))
            .unwrap();

        // ACT
        let result = harness.driver.shutdown(&harness.clock, deadline);

        // ASSERT
        result.unwrap();
        assert!(harness.driver.runtime().is_drained());
        assert_eq!(harness.journal.len(), 1);
    }

    #[test]
    fn shutdown_without_sync_is_ok() {
        // ARRANGE
        let mut harness = Harness::with_controllers(&[], Vec::new());
        let deadline = harness
            .clock
            .now()
            .checked_add(Duration::from_secs(1))
            .unwrap();

        // ACT
        let result = harness.driver.shutdown(&harness.clock, deadline);

        // ASSERT
        result.unwrap();
        assert!(harness.driver.runtime().is_shutdown());
    }

    #[test]
    fn next_wake_ignores_stale_controller_hint() {
        // ARRANGE
        let mut machine = TestMachine::new(Behavior::Terminal);
        machine.stale_wake = true;
        let mut harness = Harness::new(machine, &[]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let wake = harness.driver.runtime().next_wake(harness.clock.now());
        let ticked = harness.driver.tick(&harness.clock).unwrap();

        // ASSERT
        assert_eq!(wake, None);
        assert!(!ticked);
    }

    #[test]
    fn tick_before_sync_does_nothing() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Terminal), &["a"]);

        // ACT
        let ticked = harness.driver.tick(&harness.clock).unwrap();

        // ASSERT
        assert!(!ticked);
        assert_eq!(harness.journal.len(), 0);
    }

    #[test]
    fn sync_is_idempotent() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Terminal), &["a"]);

        // ACT
        let first = harness.driver.sync(&harness.clock);
        let second = harness.driver.sync(&harness.clock);

        // ASSERT
        first.unwrap();
        second.unwrap();
    }

    #[test]
    fn blocked_waits_until_deadline() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Blocked), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();
        let now = harness.clock.now();
        let until = now.checked_add(Duration::from_millis(10)).unwrap();

        // ACT
        let first = harness.driver.tick(&harness.clock).unwrap();
        let wake = harness.driver.runtime().next_wake(now);
        harness.clock.advance(Duration::from_millis(10));
        let second = harness.driver.tick(&harness.clock).unwrap();

        // ASSERT
        assert!(first);
        assert_eq!(wake, Some(until));
        assert!(second);
        assert_eq!(harness.journal.last().unwrap().outcome, Outcome::Done);
    }

    #[test]
    fn permanent_retry_does_not_requeue() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::PermanentRetry), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let ticked = harness.driver.tick(&harness.clock).unwrap();
        let wake = harness.driver.runtime().next_wake(harness.clock.now());

        // ASSERT
        assert!(ticked);
        assert_eq!(wake, None);
        assert_eq!(harness.journal.len(), 1);
    }

    #[test]
    fn max_retries_drops_key() {
        // ARRANGE
        let mut harness = Harness::with_definition(
            TestMachine::new(Behavior::Retry),
            &["a"],
            &LIMITED_CONTROLLER,
        );
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let first = harness.driver.tick(&harness.clock).unwrap();
        harness.clock.advance(Duration::from_millis(5));
        let second = harness.driver.tick(&harness.clock).unwrap();
        let wake = harness.driver.runtime().next_wake(harness.clock.now());

        // ASSERT
        assert!(first);
        assert!(second);
        assert_eq!(wake, None);
        assert!(harness.driver.runtime().is_drained());
    }

    #[test]
    fn two_controllers_reconcile_same_kind() {
        // ARRANGE
        let controllers: Vec<Box<dyn ControllerHandle>> = vec![
            Box::new(TestController::with_definition(
                TestMachine::new(Behavior::Terminal),
                &CONTROLLER,
            )),
            Box::new(TestController::with_definition(
                TestMachine::new(Behavior::Terminal),
                &SECOND_CONTROLLER,
            )),
        ];
        let mut harness = Harness::with_controllers(&["a"], controllers);
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let ticked = harness.driver.tick(&harness.clock).unwrap();
        let names: Vec<&'static str> = harness
            .journal
            .records()
            .iter()
            .map(|entry| entry.controller)
            .collect();

        // ASSERT
        assert!(ticked);
        assert_eq!(names, ["test", "test-two"]);
    }

    #[test]
    fn parallel_concurrency_is_serial() {
        // ARRANGE
        let mut harness = Harness::with_definition(
            TestMachine::new(Behavior::Terminal),
            &["a", "b"],
            &PARALLEL_CONTROLLER,
        );
        harness.driver.sync(&harness.clock).unwrap();

        // ACT
        let first = harness.driver.tick(&harness.clock).unwrap();
        let after_first = harness.journal.len();
        let second = harness.driver.tick(&harness.clock).unwrap();
        let after_second = harness.journal.len();

        // ASSERT
        assert!(first);
        assert!(second);
        assert_eq!(after_first, 1);
        assert_eq!(after_second, 2);
    }

    #[test]
    fn second_shutdown_is_ok() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::Terminal), &["a"]);
        harness.driver.sync(&harness.clock).unwrap();
        let deadline = harness
            .clock
            .now()
            .checked_add(Duration::from_secs(1))
            .unwrap();
        harness.driver.shutdown(&harness.clock, deadline).unwrap();

        // ACT
        let result = harness.driver.shutdown(&harness.clock, deadline);

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn run_stops_and_drains() {
        // ARRANGE
        let mut harness = Harness::new(TestMachine::new(Behavior::EffectThenDone), &["a"]);
        let stop = CountingStop {
            remaining: Cell::new(3),
        };

        // ACT
        let result = harness.driver.run(&harness.clock, &stop);
        let shutdown = harness.driver.runtime().is_shutdown();
        let drained = harness.driver.runtime().is_drained();

        // ASSERT
        result.unwrap();
        assert!(shutdown);
        assert!(drained);
    }
}
