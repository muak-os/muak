//! Link model tests.

#[cfg(test)]
mod tests {
    use net_resource::definition::LINK;
    use net_resource::model::{Link, LinkKind, LinkStatus};
    use reconcile_core::condition::{Condition, State, Type};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::resource::Resource as _;
    use reconcile_core::spec::Conditioned as _;
    use reconcile_core::text::{Message, Reason};

    #[test]
    fn default_kind_is_dummy() {
        // ARRANGE
        let expected = LinkKind::Dummy;

        // ACT
        let actual = LinkKind::default();

        // ASSERT
        assert_eq!(actual, expected);
    }

    #[test]
    fn status_conditions_round_trip() {
        // ARRANGE
        let mut status = LinkStatus::default();
        let condition = Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new("DummyPresent"),
            message: Message::new("Dummy link present"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(10),
        };

        // ACT
        let inserted = status.conditions_mut().set(condition, Timestamp::new(10));

        // ASSERT
        assert!(inserted);
        assert_eq!(status.conditions().get(Type::READY), Some(&condition));
    }

    #[test]
    fn definition_exposes_identity_and_columns() {
        // ARRANGE
        // ACT
        let kind = LINK.kind.as_str();

        // ASSERT
        assert_eq!(kind, "Link");
        assert_eq!(Link::KIND, LINK.kind);
        assert_eq!(LINK.plural, "links");
        assert_eq!(LINK.singular, "link");
        assert_eq!(LINK.short_names, &["ln"]);
        assert_eq!(u8::from(LINK.status), 1);
        assert_eq!(LINK.print_columns.len(), 2);
    }
}
