//! Condition transition time and set behavior tests.

#[cfg(test)]
mod tests {
    use reconcile_core::bounded::InsertError;
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::spec::Conditioned;
    use reconcile_core::text::{Message, Reason};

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

    fn condition(type_: Type, status: State, reason: &'static str) -> Condition {
        Condition {
            type_,
            status,
            reason: Reason::new(reason),
            message: Message::new("observed"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(0),
        }
    }

    #[test]
    fn first_set_uses_now_and_same_status_keeps_transition() {
        // ARRANGE
        let mut set = Set::default();
        let first = condition(Type::READY, State::True, "First");
        let first_time = Timestamp::new(100);
        let same_status = condition(Type::READY, State::True, "Second");
        let second_time = Timestamp::new(200);
        let changed_status = condition(Type::READY, State::False, "Third");
        let third_time = Timestamp::new(300);

        // ACT
        let inserted = set.set(first, first_time);
        let initial = set.get(Type::READY).unwrap().clone();
        let replaced = set.set(same_status, second_time);
        let kept = set.get(Type::READY).unwrap().clone();
        let switched_result = set.set(changed_status, third_time);
        let switched = set.get(Type::READY).unwrap().clone();

        // ASSERT
        assert_eq!(inserted, Ok(()));
        assert_eq!(replaced, Ok(()));
        assert_eq!(switched_result, Ok(()));
        assert_eq!(initial.last_transition_time, first_time);
        assert_eq!(kept.last_transition_time, first_time);
        assert_eq!(kept.reason, Reason::new("Second"));
        assert_eq!(switched.last_transition_time, third_time);
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn distinct_condition_types_coexist() {
        // ARRANGE
        let mut set = Set::default();
        let ready = condition(Type::READY, State::True, "Ready");
        let degraded = condition(Type::DEGRADED, State::False, "Degraded");

        // ACT
        let stored_ready = set.set(ready, Timestamp::new(10));
        let stored_degraded = set.set(degraded, Timestamp::new(20));

        // ASSERT
        assert_eq!(stored_ready, Ok(()));
        assert_eq!(stored_degraded, Ok(()));
        assert_eq!(set.len(), 2);
        assert_eq!(
            set.get(Type::READY).map(|condition| condition.status),
            Some(State::True)
        );
        assert_eq!(
            set.get(Type::DEGRADED).map(|condition| condition.status),
            Some(State::False)
        );
    }

    #[test]
    fn remove_updates_len_and_emptiness() {
        // ARRANGE
        let mut set = Set::default();
        let seeded_ready = set.set(
            condition(Type::READY, State::True, "Ready"),
            Timestamp::new(10),
        );
        let seeded_degraded = set.set(
            condition(Type::DEGRADED, State::False, "Degraded"),
            Timestamp::new(20),
        );

        // ACT
        let removed_ready = set.remove(Type::READY);
        let len_after_first = set.len();
        let empty_after_first = set.is_empty();
        let removed_degraded = set.remove(Type::DEGRADED);
        let len_after_second = set.len();
        let empty_after_second = set.is_empty();

        // ASSERT
        assert_eq!(seeded_ready, Ok(()));
        assert_eq!(seeded_degraded, Ok(()));
        assert!(removed_ready);
        assert!(removed_degraded);
        assert_eq!(len_after_first, 1);
        assert!(!empty_after_first);
        assert_eq!(len_after_second, 0);
        assert!(empty_after_second);
    }

    #[test]
    fn set_returns_full_when_no_slot_remains() {
        // ARRANGE
        let names = ["A", "B", "C", "D", "E", "F", "G", "H"];
        let mut set = Set::default();
        let now = Timestamp::new(10);

        // ACT
        for name in names {
            assert_eq!(
                set.set(condition(Type::new(name), State::True, "Ready"), now),
                Ok(())
            );
        }
        let full = set.is_full();
        let overflowing = set.set(condition(Type::new("I"), State::True, "Ready"), now);

        // ASSERT
        assert_eq!(set.len(), Set::CAPACITY);
        assert!(full);
        assert_eq!(overflowing, Err(InsertError::Full));
    }

    #[test]
    fn replacing_a_condition_succeeds_when_the_set_is_full() {
        // ARRANGE
        let names = ["A", "B", "C", "D", "E", "F", "G", "H"];
        let mut set = Set::default();
        let now = Timestamp::new(10);
        for name in names {
            assert_eq!(
                set.set(condition(Type::new(name), State::True, "Ready"), now),
                Ok(())
            );
        }
        let replacement = condition(Type::new("A"), State::False, "Changed");

        // ACT
        let replaced = set.set(replacement, Timestamp::new(20));
        let stored = set.get(Type::new("A")).unwrap();

        // ASSERT
        assert_eq!(replaced, Ok(()));
        assert_eq!(set.len(), Set::CAPACITY);
        assert_eq!(stored.status, State::False);
    }

    #[test]
    fn conditioned_round_trips_the_condition_set() {
        // ARRANGE
        let mut status = TestStatus::default();
        let ready = condition(Type::READY, State::True, "Ready");

        // ACT
        let stored = status.conditions_mut().set(ready, Timestamp::new(10));
        let conditions = status.conditions();

        // ASSERT
        assert_eq!(stored, Ok(()));
        assert_eq!(conditions.len(), 1);
        assert_eq!(
            conditions
                .get(Type::READY)
                .map(|condition| condition.status),
            Some(State::True)
        );
    }

    #[test]
    fn runtime_message_survives_into_a_condition() {
        // ARRANGE
        let interface = String::from("muak-dummy0");
        let message = format!("{interface} is down: EPERM");
        let mut set = Set::default();
        let degraded = Condition {
            type_: Type::DEGRADED,
            status: State::False,
            reason: Reason::owned(format!("{interface}Down")),
            message: Message::owned(message.clone()),
            observed_generation: Generation::new(2),
            last_transition_time: Timestamp::new(0),
        };

        // ACT
        let inserted = set.set(degraded, Timestamp::new(10));
        let stored = set.get(Type::DEGRADED).unwrap();

        // ASSERT
        assert_eq!(inserted, Ok(()));
        assert_eq!(stored.message.as_str(), message);
        assert_eq!(stored.reason.as_str(), format!("{interface}Down"));
    }

    #[test]
    fn insertion_order_does_not_affect_equality() {
        // ARRANGE
        let ready = condition(Type::READY, State::True, "Ready");
        let degraded = condition(Type::DEGRADED, State::False, "Degraded");
        let now = Timestamp::new(10);
        let mut forward = Set::default();
        let mut reverse = Set::default();

        // ACT
        let forward_ready = forward.set(ready.clone(), now);
        let forward_degraded = forward.set(degraded.clone(), now);
        let reverse_degraded = reverse.set(degraded, now);
        let reverse_ready = reverse.set(ready, now);

        // ASSERT
        assert_eq!(forward_ready, Ok(()));
        assert_eq!(forward_degraded, Ok(()));
        assert_eq!(reverse_degraded, Ok(()));
        assert_eq!(reverse_ready, Ok(()));
        assert_eq!(forward, reverse);
    }
}
