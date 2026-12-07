//! Type erased resource round-trip tests.

#[cfg(test)]
mod tests {
    use reconcile_core::any::ErasedResource;
    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{Key, Kind, Name, Namespace};
    use reconcile_core::meta::{Meta, Timestamp, Uid};
    use reconcile_core::resource::Resource;

    #[derive(Clone, Default)]
    struct TestSpec {
        value: u32,
    }

    #[derive(Clone, Default)]
    struct TestStatus {
        ready: bool,
    }

    #[derive(Clone)]
    struct TestResource {
        meta: Meta,
        spec: TestSpec,
        status: TestStatus,
    }

    impl Resource for TestResource {
        const KIND: Kind = Kind::new("Test");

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

    #[test]
    fn erased_resource_round_trips_through_the_box() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let resource = TestResource::new(meta, TestSpec { value: 7 }, TestStatus { ready: true });
        let boxed: Box<dyn ErasedResource> = Box::new(resource);

        // ACT
        let mut cloned = boxed.clone_box();
        let same_type = cloned.as_any().downcast_ref::<TestResource>().is_some();
        let spec = cloned
            .spec_any()
            .downcast_ref::<TestSpec>()
            .map(|spec| spec.value);
        let key_matches = *cloned.key() == key;
        let status = cloned
            .status_any_mut()
            .downcast_mut::<TestStatus>()
            .map(|status| status.ready);

        // ASSERT
        assert!(same_type);
        assert_eq!(spec, Some(7));
        assert!(key_matches);
        assert_eq!(status, Some(true));
    }

    #[test]
    fn clone_box_produces_an_independent_copy() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let resource = TestResource::new(meta, TestSpec { value: 7 }, TestStatus { ready: true });
        let boxed: Box<dyn ErasedResource> = Box::new(resource);
        let mut cloned = boxed.clone_box();

        // ACT
        cloned
            .status_any_mut()
            .downcast_mut::<TestStatus>()
            .unwrap()
            .ready = false;
        let original = boxed
            .status_any()
            .downcast_ref::<TestStatus>()
            .map(|status| status.ready);
        let copy = cloned
            .status_any()
            .downcast_ref::<TestStatus>()
            .map(|status| status.ready);

        // ASSERT
        assert_eq!(original, Some(true));
        assert_eq!(copy, Some(false));
    }

    #[test]
    fn mutations_through_the_box_are_visible() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let resource = TestResource::new(meta, TestSpec { value: 7 }, TestStatus::default());
        let mut boxed: Box<dyn ErasedResource> = Box::new(resource);
        let new_uid = Uid::new(9);

        // ACT
        boxed.meta_mut().uid = new_uid;
        let meta_uid = boxed.meta().uid;
        boxed
            .as_any_mut()
            .downcast_mut::<TestResource>()
            .unwrap()
            .spec
            .value = 5;
        let spec = boxed
            .spec_any()
            .downcast_ref::<TestSpec>()
            .map(|spec| spec.value);

        // ASSERT
        assert_eq!(meta_uid, new_uid);
        assert_eq!(spec, Some(5));
    }
}
