//! Link snapshot integration tests.

pub mod common;

#[cfg(test)]
mod tests {
    use core::mem::size_of;

    use netmodel::{AdminState, CarrierState, LinkId, LinkKind, LinkState};

    use crate::common;

    #[test]
    fn has_carrier_follows_state() {
        // ARRANGE
        let up = common::link("eth0", LinkState::Up);
        let down = common::link("eth0", LinkState::Down);

        // ACT / ASSERT
        assert!(up.has_carrier());
        assert!(!down.has_carrier());
    }

    #[test]
    fn dormant_and_no_carrier_have_no_carrier() {
        // ARRANGE
        let dormant = common::link("eth0", LinkState::Dormant);
        let no_carrier = common::link("eth0", LinkState::NoCarrier);

        // ACT / ASSERT
        assert!(!dormant.has_carrier());
        assert!(!no_carrier.has_carrier());
    }

    #[test]
    fn unknown_carrier_while_admin_up_is_usable() {
        // ARRANGE
        let link = common::link_with_parts(
            "eth0",
            LinkId::new(2),
            AdminState::Up,
            CarrierState::Unknown,
        );

        // ACT
        let state = link.state();

        // ASSERT
        assert_eq!(state, LinkState::Up);
        assert!(link.has_carrier());
    }

    #[test]
    fn admin_state_is_reported_independently_of_carrier() {
        // ARRANGE
        let link =
            common::link_with_parts("eth0", LinkId::new(2), AdminState::Up, CarrierState::Down);

        // ACT / ASSERT
        assert!(link.is_admin_up());
        assert!(!link.has_carrier());
        assert_eq!(link.state(), LinkState::NoCarrier);
    }

    #[test]
    fn link_id_roundtrips_through_new_and_get() {
        // ARRANGE
        let value = 42_u32;

        // ACT
        let id = LinkId::new(value);

        // ASSERT
        assert_eq!(id.get(), value);
    }

    #[test]
    fn link_id_is_copy_and_compares_by_value() {
        // ARRANGE
        let id = LinkId::new(9);
        let same = LinkId::new(9);
        let other = LinkId::new(10);

        // ACT
        let copied = id;

        // ASSERT
        assert_eq!(size_of::<LinkId>(), size_of::<u32>());
        assert_eq!(copied, id);
        assert_eq!(id, same);
        assert_ne!(id, other);
        assert!(id < other);
    }

    #[test]
    fn link_kind_variants_are_distinct() {
        // ARRANGE
        let ethernet = LinkKind::Ethernet;

        // ACT
        let copied = ethernet;

        // ASSERT
        assert_eq!(copied, ethernet);
        assert_ne!(ethernet, LinkKind::Loopback);
        assert_ne!(LinkKind::Virtual, LinkKind::Tunnel);
    }
}
