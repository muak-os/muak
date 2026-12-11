//! Behaviour tests for the link controller handle.

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::Instant;

    use net_controller::handle::{CONTROLLER_DEFINITION, LinkController};
    use net_controller::logic::{FINALIZER, RETRY_DELAY};
    use net_resource::definition::{DEFINITIONS, LINK};
    use net_resource::model::{Link, LinkKind, LinkSpec, LinkStatus};
    use net_resource::strings;
    use reconcile_core::condition::{Set, State, Type};
    use reconcile_core::key::{DEFAULT_NAMESPACE, Key, Name};
    use reconcile_core::meta::Timestamp;
    use reconcile_core::registry::Registry;
    use reconcile_core::resource::Resource as _;
    use reconcile_core::text::Reason;
    use reconcile_runtime::audit::{InMemoryJournal, JournalSink};
    use reconcile_runtime::definitions::Concurrency;
    use reconcile_runtime::effects::{AnyEffect, EffectResult, EffectSummary, Executor};
    use reconcile_runtime::engine::ControllerRuntime;
    use reconcile_runtime::handles::{ControllerHandle as _, ReconcileContext};
    use reconcile_runtime::observer::{ObservationBatch, Observer};
    use reconcile_runtime::outcome::{Outcome, ReconcileReport, RetryClass};
    use reconcile_runtime::stages::ActionSummary;
    use reconcile_store::document::Document;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{Precondition, Store};
    use reconcile_store::updates::StatusUpdate;

    #[derive(Default)]
    struct TestExecutor {
        effects: Vec<&'static str>,
    }

    impl Executor for TestExecutor {
        fn execute(&mut self, effect: &dyn AnyEffect) -> EffectResult {
            self.effects.push(effect.summary().kind);

            EffectResult::Succeeded
        }
    }

    #[derive(Default)]
    struct FailingExecutor {
        effects: Vec<&'static str>,
    }

    impl Executor for FailingExecutor {
        fn execute(&mut self, effect: &dyn AnyEffect) -> EffectResult {
            self.effects.push(effect.summary().kind);

            EffectResult::Failed {
                reason: Reason::new(strings::IO_ERROR),
                class: RetryClass::Transient,
            }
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

    fn key_named(name: &str) -> Key {
        Key::new(DEFAULT_NAMESPACE, LINK.kind, Name::new(name).unwrap())
    }

    fn key() -> Key {
        key_named("muak-dummy0")
    }

    fn spec() -> LinkSpec {
        LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu: Some(1500),
        }
    }

    fn store_with(keys: &[Key]) -> MemoryStore {
        let mut store = MemoryStore::new(Registry::new(DEFINITIONS));
        let documents = keys
            .iter()
            .map(|key| Document::new(LINK.api_version, LINK.kind, key.name, spec()))
            .collect::<Vec<_>>();
        store.apply(&documents, Timestamp::new(0)).unwrap();

        store
    }

    fn store() -> MemoryStore {
        store_with(&[key()])
    }

    fn status() -> LinkStatus {
        LinkStatus {
            ready: true,
            admin: true,
            mtu: Some(1500),
            conditions: Set::default(),
        }
    }

    fn reconcile_once(
        controller: &mut LinkController,
        store: &mut dyn Store,
        executor: &mut dyn Executor,
        observer: &mut dyn Observer,
        journal: &mut dyn JournalSink,
        key: &Key,
        timestamp: Timestamp,
    ) -> ReconcileReport {
        let mut ctx = ReconcileContext {
            store,
            executor,
            observer,
            journal,
            now: Instant::now(),
            timestamp,
        };
        controller.reconcile(&mut ctx, key).unwrap()
    }

    #[test]
    fn reconcile_adds_the_finalizer_and_requests_the_dummy_link() {
        // ARRANGE
        let key = key();
        let mut store = store();
        let mut executor = TestExecutor::default();
        let mut observer = TestObserver;
        let mut journal = InMemoryJournal::new();
        let mut controller = LinkController::new();

        // ACT
        let report = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &key,
            Timestamp::new(20),
        );
        let stored = store.get(&key).unwrap().unwrap();

        // ASSERT
        assert_eq!(report.outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(
            report.actions,
            vec![ActionSummary {
                action: "add-finalizer",
                value: FINALIZER,
            }]
        );
        assert_eq!(
            report.effects,
            vec![EffectSummary {
                kind: "ensure-dummy",
            }]
        );
        assert!(stored.meta().finalizers.contains(FINALIZER));
        assert_eq!(executor.effects, vec!["ensure-dummy"]);
        let status = stored.status().downcast_ref::<LinkStatus>().unwrap();
        let progressing = status.conditions.get(Type::PROGRESSING).unwrap();
        assert_eq!(progressing.status, State::True);
        assert_eq!(progressing.reason, Reason::new(strings::CREATING_LINK));
        assert_eq!(stored.meta().observed_generation, stored.meta().generation);
    }

    #[test]
    fn reconcile_reports_converged_for_a_ready_link() {
        // ARRANGE
        let key = key();
        let mut store = store();
        store
            .add_finalizer(&key, FINALIZER, Precondition::default(), Timestamp::new(10))
            .unwrap();
        let generation = store.get(&key).unwrap().unwrap().meta().generation;
        store
            .update_status(
                &key,
                StatusUpdate::new(generation, status()),
                Precondition::default(),
                Timestamp::new(15),
            )
            .unwrap();
        let mut executor = TestExecutor::default();
        let mut observer = TestObserver;
        let mut journal = InMemoryJournal::new();
        let mut controller = LinkController::new();

        // ACT
        let report = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &key,
            Timestamp::new(20),
        );
        let stored = store.get(&key).unwrap().unwrap();

        // ASSERT
        assert_eq!(report.outcome, Outcome::Done);
        assert_eq!(report.actions, Vec::new());
        assert_eq!(report.effects, Vec::new());
        assert_eq!(executor.effects, Vec::<&str>::new());
        let status = stored.status().downcast_ref::<LinkStatus>().unwrap();
        let ready = status.conditions.get(Type::READY).unwrap();
        let progressing = status.conditions.get(Type::PROGRESSING).unwrap();
        let degraded = status.conditions.get(Type::DEGRADED).unwrap();
        assert_eq!(ready.status, State::True);
        assert_eq!(ready.reason, Reason::new(strings::CONVERGED));
        assert_eq!(progressing.status, State::False);
        assert_eq!(degraded.status, State::False);
        assert_eq!(degraded.reason, Reason::new(strings::CONVERGED));
    }

    #[test]
    fn executor_failure_degrades_and_retries() {
        // ARRANGE
        let key = key();
        let mut store = store();
        let mut executor = FailingExecutor::default();
        let mut observer = TestObserver;
        let mut journal = InMemoryJournal::new();
        let mut controller = LinkController::new();

        // ACT
        let first = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &key,
            Timestamp::new(20),
        );
        let second = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &key,
            Timestamp::new(25),
        );
        let stored = store.get(&key).unwrap().unwrap();

        // ASSERT
        assert_eq!(first.outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(
            second.outcome,
            Outcome::Retry {
                class: RetryClass::Transient
            }
        );
        assert_eq!(second.effects, Vec::new());
        let status = stored.status().downcast_ref::<LinkStatus>().unwrap();
        let degraded = status.conditions.get(Type::DEGRADED).unwrap();
        assert_eq!(degraded.status, State::True);
        assert_eq!(degraded.reason, Reason::new(strings::IO_ERROR));
    }

    #[test]
    fn effect_failure_is_scoped_to_its_key() {
        // ARRANGE
        let first = key_named("muak-dummy0");
        let second = key_named("muak-dummy1");
        let mut store = store_with(&[first, second]);
        let mut executor = FailingExecutor::default();
        let mut observer = TestObserver;
        let mut journal = InMemoryJournal::new();
        let mut controller = LinkController::new();
        let _first = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &first,
            Timestamp::new(20),
        );

        // ACT
        let report = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &second,
            Timestamp::new(25),
        );
        let stored = store.get(&second).unwrap().unwrap();

        // ASSERT
        assert_eq!(report.outcome, Outcome::Requeue { after: RETRY_DELAY });
        let status = stored.status().downcast_ref::<LinkStatus>().unwrap();
        assert!(status.conditions.get(Type::DEGRADED).is_none());
    }

    #[test]
    fn deletion_removes_the_resource_once_the_finalizer_clears() {
        // ARRANGE
        let key = key();
        let mut store = store();
        store
            .add_finalizer(&key, FINALIZER, Precondition::default(), Timestamp::new(10))
            .unwrap();
        store
            .delete(&key, Precondition::default(), Timestamp::new(15))
            .unwrap();
        let mut executor = TestExecutor::default();
        let mut observer = TestObserver;
        let mut journal = InMemoryJournal::new();
        let mut controller = LinkController::new();

        // ACT
        let first = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &key,
            Timestamp::new(20),
        );
        let second = reconcile_once(
            &mut controller,
            &mut store,
            &mut executor,
            &mut observer,
            &mut journal,
            &key,
            Timestamp::new(25),
        );
        let stored = store.get(&key).unwrap();

        // ASSERT
        assert_eq!(first.outcome, Outcome::Requeue { after: RETRY_DELAY });
        assert_eq!(first.effects, vec![EffectSummary { kind: "delete" }]);
        assert_eq!(second.outcome, Outcome::Done);
        assert_eq!(
            second.actions,
            vec![ActionSummary {
                action: "remove-finalizer",
                value: FINALIZER,
            }]
        );
        assert!(stored.is_none());
        assert_eq!(executor.effects, vec!["delete"]);
    }

    #[test]
    fn register_leaves_the_runtime_running() {
        // ARRANGE
        let store = MemoryStore::new(Registry::new(DEFINITIONS));
        let mut runtime = ControllerRuntime::new(
            Box::new(store),
            Registry::new(DEFINITIONS),
            Box::new(TestExecutor::default()),
            Box::new(TestObserver),
            Box::new(InMemoryJournal::new()),
        );

        // ACT
        net_controller::register(&mut runtime);

        // ASSERT
        assert!(!runtime.is_shutdown());
    }

    #[test]
    fn controller_definition_matches_the_link_contract() {
        // ARRANGE
        let controller = LinkController::new();
        let kinds = [Link::KIND].as_slice();

        // ACT
        let definition = controller.definition();
        let wake = controller.next_wake(Instant::now());

        // ASSERT
        assert_eq!(definition, &CONTROLLER_DEFINITION);
        assert_eq!(definition.name, "link");
        assert_eq!(definition.group, "muak.dev");
        assert_eq!(definition.inputs, kinds);
        assert_eq!(definition.outputs, kinds);
        assert_eq!(definition.owns, kinds);
        assert_eq!(definition.concurrency, Concurrency::Serial);
        assert_eq!(definition.rate_limiter.base, Duration::from_millis(5));
        assert_eq!(definition.rate_limiter.cap, Duration::from_secs(1000));
        assert_eq!(definition.rate_limiter.max_retries, 15);
        assert_eq!(definition.sync_timeout, Duration::from_secs(5));
        assert_eq!(wake, None);
    }
}
