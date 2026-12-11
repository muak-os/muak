//! Integration tests for the namespace set.

#[cfg(test)]
mod tests {
    use sandbox::namespace::Set;

    const ALL: [Set; 7] = [
        Set::MOUNT,
        Set::NETWORK,
        Set::IPC,
        Set::UTS,
        Set::CGROUP,
        Set::USER,
        Set::PID,
    ];

    #[test]
    fn every_kind_is_a_distinct_single_bit() {
        // ARRANGE
        let mut bits = [0_u32; 7];

        // ACT
        for (position, kind) in ALL.into_iter().enumerate() {
            bits[position] = kind.bits();
        }

        // ASSERT
        for (position, value) in bits.into_iter().enumerate() {
            assert_eq!(value.count_ones(), 1, "kind {position} is not a single bit");
            assert!(
                !bits[..position].contains(&value),
                "kind {position} repeats bit {value:#x}"
            );
        }
    }

    #[test]
    fn empty_set_ignores_every_kind() {
        // ARRANGE
        let set = Set::empty();

        // ACT
        let contained = set.contains(Set::MOUNT);
        let intersecting = set.intersects(Set::MOUNT);
        let empty = set.is_empty();

        // ASSERT
        assert!(!contained);
        assert!(!intersecting);
        assert!(empty);
        assert!(set.contains(Set::empty()));
    }

    #[test]
    fn union_tracks_what_was_inserted() {
        // ARRANGE
        let set = Set::MOUNT.insert(Set::UTS);

        // ACT
        let both = set.contains(Set::MOUNT.insert(Set::UTS));
        let has_mount = set.intersects(Set::MOUNT);
        let has_network = set.intersects(Set::NETWORK);
        let subset = set.contains(Set::MOUNT);
        let missing = set.contains(Set::MOUNT.insert(Set::CGROUP));
        let empty = set.is_empty();

        // ASSERT
        assert!(both);
        assert!(has_mount);
        assert!(!has_network);
        assert!(subset);
        assert!(!missing);
        assert!(!empty);
    }

    #[test]
    fn flags_yield_one_kind_per_bit_in_order() {
        // ARRANGE
        let set = Set::UTS.insert(Set::MOUNT);

        // ACT
        let flags: Vec<_> = set.flags().collect();

        // ASSERT
        assert_eq!(flags, [Set::MOUNT, Set::UTS]);
    }

    #[test]
    fn flags_of_a_single_kind_yield_exactly_that_kind() {
        // ARRANGE
        let mut counts = [0_usize; 7];

        // ACT
        for (position, kind) in ALL.into_iter().enumerate() {
            counts[position] = kind.flags().count();
        }

        // ASSERT
        assert_eq!(counts, [1; 7]);
    }

    #[test]
    fn every_kind_lands_in_exactly_one_of_the_two_sides() {
        // ARRANGE
        let mut creation = [false; 7];
        let mut unshared = [false; 7];

        // ACT
        for (position, kind) in ALL.into_iter().enumerate() {
            creation[position] = kind.at_creation().contains(kind);
            unshared[position] = kind.in_child().contains(kind);
        }

        // ASSERT
        for position in 0..ALL.len() {
            let sides = u8::from(creation[position]) + u8::from(unshared[position]);
            assert_eq!(sides, 1, "kind {position} is on {sides} sides");
        }
    }

    #[test]
    fn only_the_user_and_pid_namespaces_are_created_with_the_child() {
        // ARRANGE
        let creation_time = Set::USER.insert(Set::PID);

        // ACT
        let created = creation_time.at_creation();
        let unshared = creation_time.in_child();

        // ASSERT
        assert!(
            created.contains(Set::USER),
            "USER must be created, not unshared"
        );
        assert!(
            created.contains(Set::PID),
            "PID must be created, not unshared"
        );
        assert!(unshared.is_empty(), "nothing is unshared, got {unshared:?}");
        let others = ALL
            .into_iter()
            .filter(|kind| !creation_time.contains(*kind));
        for kind in others {
            assert!(
                kind.in_child().contains(kind) && !kind.at_creation().contains(kind),
                "{kind:?} must be unshared by the child"
            );
        }
    }
}
