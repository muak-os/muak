//! Finalizer and owner set tests.

#[cfg(test)]
mod tests {
    use reconcile_core::bounded::InsertError;
    use reconcile_core::key::{Kind, Name};
    use reconcile_core::meta::Uid;
    use reconcile_core::{finalizer, owner};

    #[test]
    fn finalizer_insert_duplicate_and_remove() {
        // ARRANGE
        let mut set = finalizer::Set::default();

        // ACT
        let first = set.insert("muak.os/network");
        let duplicate = set.insert("muak.os/network");
        let present = set.contains("muak.os/network");
        let removed = set.remove("muak.os/network");
        let still_present = set.contains("muak.os/network");

        // ASSERT
        assert_eq!(first, Ok(()));
        assert_eq!(duplicate, Err(InsertError::Duplicate));
        assert!(present);
        assert!(removed);
        assert!(!still_present);
    }

    #[test]
    fn finalizer_set_fills_to_capacity() {
        // ARRANGE
        let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let mut set = finalizer::Set::default();

        // ACT
        for name in names {
            set.insert(name).unwrap();
        }
        let full = set.is_full();
        let overflowing = set.insert("i");

        // ASSERT
        assert_eq!(set.len(), finalizer::Set::CAPACITY);
        assert!(full);
        assert_eq!(overflowing, Err(InsertError::Full));
    }

    #[test]
    fn owner_set_insert_duplicate_and_remove() {
        // ARRANGE
        let owner_ref = owner::Ref {
            uid: Uid::new(1),
            kind: Kind::new("Parent"),
            name: Name::new("first").unwrap(),
        };
        let mut set = owner::Set::default();

        // ACT
        let first = set.insert(owner_ref);
        let duplicate = set.insert(owner_ref);
        let present = set.contains(Uid::new(1));
        let removed = set.remove(Uid::new(1));
        let still_present = set.contains(Uid::new(1));

        // ASSERT
        assert_eq!(first, Ok(()));
        assert_eq!(duplicate, Err(InsertError::Duplicate));
        assert!(present);
        assert!(removed);
        assert!(!still_present);
    }

    #[test]
    fn finalizer_insertion_order_does_not_affect_equality() {
        // ARRANGE
        let mut forward = finalizer::Set::default();
        let mut reverse = finalizer::Set::default();

        // ACT
        forward.insert("muak.os/network").unwrap();
        forward.insert("muak.os/storage").unwrap();
        reverse.insert("muak.os/storage").unwrap();
        reverse.insert("muak.os/network").unwrap();

        // ASSERT
        assert_eq!(forward, reverse);
    }

    #[test]
    fn owner_insertion_order_does_not_affect_equality() {
        // ARRANGE
        let make = |uid| owner::Ref {
            uid: Uid::new(uid),
            kind: Kind::new("Parent"),
            name: Name::new("child").unwrap(),
        };
        let mut forward = owner::Set::default();
        let mut reverse = owner::Set::default();

        // ACT
        forward.insert(make(1)).unwrap();
        forward.insert(make(2)).unwrap();
        reverse.insert(make(2)).unwrap();
        reverse.insert(make(1)).unwrap();

        // ASSERT
        assert_eq!(forward, reverse);
    }

    #[test]
    fn owner_set_equality_compares_the_whole_reference() {
        // ARRANGE
        let make = |uid, name: &str| owner::Ref {
            uid: Uid::new(uid),
            kind: Kind::new("Parent"),
            name: Name::new(name).unwrap(),
        };
        let mut left = owner::Set::default();
        let mut right = owner::Set::default();
        left.insert(make(1, "child")).unwrap();
        right.insert(make(1, "other")).unwrap();

        // ACT
        let equal = left == right;

        // ASSERT
        assert!(!equal);
    }

    #[test]
    fn owner_set_fills_to_capacity() {
        // ARRANGE
        let mut set = owner::Set::default();

        // ACT
        for uid in 0..4 {
            let owner_ref = owner::Ref {
                uid: Uid::new(uid),
                kind: Kind::new("Parent"),
                name: Name::new("child").unwrap(),
            };
            set.insert(owner_ref).unwrap();
        }
        let full = set.is_full();
        let overflowing = set.insert(owner::Ref {
            uid: Uid::new(4),
            kind: Kind::new("Parent"),
            name: Name::new("child").unwrap(),
        });

        // ASSERT
        assert_eq!(set.len(), owner::Set::CAPACITY);
        assert!(full);
        assert_eq!(overflowing, Err(InsertError::Full));
    }

    #[test]
    fn finalizer_duplicate_wins_over_full() {
        // ARRANGE
        let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let mut set = finalizer::Set::default();
        for name in names {
            set.insert(name).unwrap();
        }
        let full = set.is_full();

        // ACT
        let duplicate = set.insert("h");

        // ASSERT
        assert!(full);
        assert_eq!(duplicate, Err(InsertError::Duplicate));
    }

    #[test]
    fn owner_duplicate_wins_over_full() {
        // ARRANGE
        let make = |uid| owner::Ref {
            uid: Uid::new(uid),
            kind: Kind::new("Parent"),
            name: Name::new("child").unwrap(),
        };
        let mut set = owner::Set::default();
        for uid in 0..4 {
            set.insert(make(uid)).unwrap();
        }
        let full = set.is_full();

        // ACT
        let duplicate = set.insert(make(3));

        // ASSERT
        assert!(full);
        assert_eq!(duplicate, Err(InsertError::Duplicate));
    }
}
