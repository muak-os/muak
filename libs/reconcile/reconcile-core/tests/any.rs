//! Type erased resource round-trip tests.

#[cfg(test)]
mod tests {
    use reconcile_core::any::{ErasedResource, Factory};
    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{Key, Kind, Name, Namespace};
    use reconcile_core::meta::{Meta, Timestamp, Uid};
    use reconcile_core::resource::Resource;

    #[derive(Clone, Debug, Default, PartialEq)]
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

    #[test]
    fn factory_make_builds_a_resource_with_the_given_spec() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let spec = TestSpec { value: 9 };

        // ACT
        let resource = <TestResource as Factory>::make(meta, &spec);

        // ASSERT
        let resource = resource.unwrap();
        let built = resource.as_any().downcast_ref::<TestResource>().unwrap();
        assert_eq!(*built.key(), key);
        assert_eq!(built.spec, spec);
    }

    #[test]
    fn factory_spec_changed_compares_without_mutating() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let resource = <TestResource as Factory>::make(meta, &TestSpec { value: 7 }).unwrap();

        // ACT
        let unchanged =
            <TestResource as Factory>::spec_changed(resource.as_ref(), &TestSpec { value: 7 });
        let changed =
            <TestResource as Factory>::spec_changed(resource.as_ref(), &TestSpec { value: 9 });
        let wrong = <TestResource as Factory>::spec_changed(resource.as_ref(), &5_u32);

        // ASSERT
        assert_eq!(unchanged, Some(false));
        assert_eq!(changed, Some(true));
        assert_eq!(wrong, None);
        let spec = resource.spec_any().downcast_ref::<TestSpec>().unwrap();
        assert_eq!(spec.value, 7);
    }

    #[test]
    fn factory_set_spec_replaces_the_spec() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let mut resource = <TestResource as Factory>::make(meta, &TestSpec { value: 7 }).unwrap();

        // ACT
        let replaced =
            <TestResource as Factory>::set_spec(resource.as_mut(), &TestSpec { value: 9 });
        let wrong = <TestResource as Factory>::set_spec(resource.as_mut(), &5_u32);

        // ASSERT
        assert_eq!(replaced, Some(()));
        assert_eq!(wrong, None);
        let spec = resource.spec_any().downcast_ref::<TestSpec>().unwrap();
        assert_eq!(spec.value, 9);
    }

    #[test]
    fn factory_set_status_replaces_matching_status() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let mut resource = <TestResource as Factory>::make(meta, &TestSpec { value: 7 }).unwrap();

        // ACT
        let replaced =
            <TestResource as Factory>::set_status(resource.as_mut(), &TestStatus { ready: true });
        let wrong = <TestResource as Factory>::set_status(resource.as_mut(), &5_u32);

        // ASSERT
        assert_eq!(replaced, Some(()));
        assert_eq!(wrong, None);
        let status = resource.status_any().downcast_ref::<TestStatus>().unwrap();
        assert!(status.ready);
    }

    #[test]
    fn factory_rejects_a_wrong_spec_type() {
        // ARRANGE
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("sample").unwrap(),
        );
        let meta = Meta::new(key, Uid::new(1), Timestamp::new(0));
        let mut resource =
            <TestResource as Factory>::make(meta.clone(), &TestSpec { value: 7 }).unwrap();
        let wrong = 5_u32;

        // ACT
        let made = <TestResource as Factory>::make(meta, &wrong);
        let replaced = <TestResource as Factory>::set_spec(resource.as_mut(), &wrong);

        // ASSERT
        assert!(made.is_none());
        assert_eq!(replaced, None);
    }
}
