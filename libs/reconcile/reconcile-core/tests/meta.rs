//! Metadata generation, version and default tests.

#[cfg(test)]
mod tests {
    use reconcile_core::key::{Key, Kind, Name, Namespace};
    use reconcile_core::meta::{Generation, Meta, ResourceVersion, Timestamp, Uid};

    #[test]
    fn new_meta_starts_at_generation_one_and_version_one() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Link"),
            Name::new("muak-dummy0").unwrap(),
        );
        let uid = Uid::new(7);
        let created = Timestamp::new(1_000);

        // ACT
        let meta = Meta::new(key, uid, created);

        // ASSERT
        assert_eq!(meta.uid, uid);
        assert_eq!(meta.generation.get(), 1);
        assert_eq!(meta.resource_version.get(), 1);
        assert_eq!(meta.observed_generation.get(), 0);
        assert_eq!(meta.created_at, created);
        assert_eq!(meta.updated_at, created);
        assert!(meta.deletion_timestamp.is_none());
    }

    #[test]
    fn generation_next_increments() {
        // ARRANGE
        let generation = Generation::new(4);

        // ACT
        let next = generation.next();

        // ASSERT
        assert_eq!(next.get(), 5);
    }

    #[test]
    fn resource_version_next_increments() {
        // ARRANGE
        let version = ResourceVersion::new(9);

        // ACT
        let next = version.next();

        // ASSERT
        assert_eq!(next.get(), 10);
    }

    #[test]
    fn generation_and_version_next_saturate() {
        // ARRANGE
        let generation = Generation::new(u64::MAX);
        let version = ResourceVersion::new(u64::MAX);

        // ACT
        let next_generation = generation.next();
        let next_version = version.next();

        // ASSERT
        assert_eq!(next_generation.get(), u64::MAX);
        assert_eq!(next_version.get(), u64::MAX);
    }

    #[test]
    fn default_generation_is_zero() {
        // ARRANGE
        let generation = Generation::default();

        // ACT
        let value = generation.get();

        // ASSERT
        assert_eq!(value, 0);
    }
}
