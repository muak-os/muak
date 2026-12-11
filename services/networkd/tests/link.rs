#![cfg(feature = "link-resource")]

//! Executor and observer tests over the mock and real network runtimes.

#[cfg(test)]
mod tests {
    use std::time::{Instant, SystemTime};

    use net_controller::effects::LinkEffect;
    use net_resource::strings;
    use net_runtime::mock::Mock;
    use networkd::link::{executor, observer};
    use reconcile_core::key::Name;
    use reconcile_core::text::Reason;
    use reconcile_runtime::effects::EffectResult;
    use reconcile_runtime::outcome::RetryClass;

    fn name(value: &str) -> Name {
        Name::new(value).expect("valid resource name")
    }

    #[tokio::test]
    async fn ensure_dummy_is_idempotent() {
        // ARRANGE
        let runtime = Mock::new(Instant::now(), SystemTime::UNIX_EPOCH);
        let effect = LinkEffect::EnsureDummy {
            name: name("muak0"),
        };

        // ACT
        let first = executor::execute(&runtime, &effect).await;
        let second = executor::execute(&runtime, &effect).await;

        // ASSERT
        assert_eq!(first, EffectResult::Succeeded);
        assert_eq!(second, EffectResult::Succeeded);
    }

    #[tokio::test]
    async fn set_effects_change_admin_and_mtu() {
        // ARRANGE
        let runtime = Mock::new(Instant::now(), SystemTime::UNIX_EPOCH);
        let name = name("muak0");
        let _created = executor::execute(&runtime, &LinkEffect::EnsureDummy { name }).await;

        // ACT
        let mtu = executor::execute(&runtime, &LinkEffect::SetMtu { name, mtu: 1400 }).await;
        let up = executor::execute(&runtime, &LinkEffect::SetUp { name }).await;
        let raised = observer::observe(&runtime, &name)
            .await
            .expect("observed status");
        let down = executor::execute(&runtime, &LinkEffect::SetDown { name }).await;
        let lowered = observer::observe(&runtime, &name)
            .await
            .expect("observed status");

        // ASSERT
        assert_eq!(mtu, EffectResult::Succeeded);
        assert_eq!(up, EffectResult::Succeeded);
        assert!(raised.ready);
        assert!(raised.admin);
        assert_eq!(raised.mtu, Some(1400));
        assert_eq!(down, EffectResult::Succeeded);
        assert!(!lowered.admin);
    }

    #[tokio::test]
    async fn delete_is_idempotent() {
        // ARRANGE
        let runtime = Mock::new(Instant::now(), SystemTime::UNIX_EPOCH);
        let name = name("muak0");
        let _created = executor::execute(&runtime, &LinkEffect::EnsureDummy { name }).await;
        let effect = LinkEffect::Delete { name };

        // ACT
        let first = executor::execute(&runtime, &effect).await;
        let second = executor::execute(&runtime, &effect).await;
        let observed = observer::observe(&runtime, &name)
            .await
            .expect("observed status");

        // ASSERT
        assert_eq!(first, EffectResult::Succeeded);
        assert_eq!(second, EffectResult::Succeeded);
        assert!(!observed.ready);
    }

    #[tokio::test]
    async fn physical_links_are_not_modified() {
        // ARRANGE
        let runtime = Mock::new(Instant::now(), SystemTime::UNIX_EPOCH);
        let name = name("eth0");
        runtime.set_link(netmodel::Link {
            name: netmodel::Name::new("eth0").expect("valid interface name"),
            index: 2,
            mac: mac::Mac::default(),
            mtu: 1500,
            admin: netmodel::AdminState::Up,
            carrier: netmodel::CarrierState::Up,
            is_virtual: false,
            master: None,
            bond: None,
        });
        let unsupported = EffectResult::Failed {
            reason: Reason::new(strings::UNSUPPORTED_KIND),
            class: RetryClass::Permanent,
        };

        // ACT
        let down = executor::execute(&runtime, &LinkEffect::SetDown { name }).await;
        let deleted = executor::execute(&runtime, &LinkEffect::Delete { name }).await;
        let observed = observer::observe(&runtime, &name)
            .await
            .expect("observed status");

        // ASSERT
        assert_eq!(down, unsupported);
        assert_eq!(deleted, unsupported);
        assert!(observed.ready);
        assert!(observed.admin);
        assert_eq!(observed.mtu, Some(1500));
    }

    #[tokio::test]
    async fn observer_maps_missing_and_present_links() {
        // ARRANGE
        let runtime = Mock::new(Instant::now(), SystemTime::UNIX_EPOCH);
        let name = name("muak0");
        let missing = observer::observe(&runtime, &name)
            .await
            .expect("observed status");
        runtime.set_link(netmodel::Link {
            name: netmodel::Name::new("muak0").expect("valid interface name"),
            index: 7,
            mac: mac::Mac::default(),
            mtu: 1300,
            admin: netmodel::AdminState::Up,
            carrier: netmodel::CarrierState::Up,
            is_virtual: true,
            master: None,
            bond: None,
        });

        // ACT
        let present = observer::observe(&runtime, &name)
            .await
            .expect("observed status");

        // ASSERT
        assert!(!missing.ready);
        assert_eq!(missing.mtu, None);
        assert!(present.ready);
        assert!(present.admin);
        assert_eq!(present.mtu, Some(1300));
    }

    #[tokio::test]
    #[ignore = "requires root and netlink"]
    async fn dummy_link_round_trips_through_the_kernel() {
        // ARRANGE
        let runtime = net_runtime_tokio::Tokio::new().expect("kernel runtime");
        let name = name(&format!("muak{}", std::process::id()));

        // ACT
        let created = executor::execute(&runtime, &LinkEffect::EnsureDummy { name }).await;
        let present = observer::observe(&runtime, &name)
            .await
            .expect("observed status");
        let mtu = executor::execute(&runtime, &LinkEffect::SetMtu { name, mtu: 1400 }).await;
        let resized = observer::observe(&runtime, &name)
            .await
            .expect("observed status");
        let up = executor::execute(&runtime, &LinkEffect::SetUp { name }).await;
        let raised = observer::observe(&runtime, &name)
            .await
            .expect("observed status");
        let deleted = executor::execute(&runtime, &LinkEffect::Delete { name }).await;
        let missing = observer::observe(&runtime, &name)
            .await
            .expect("observed status");

        // ASSERT
        assert_eq!(created, EffectResult::Succeeded);
        assert!(present.ready);
        assert_eq!(mtu, EffectResult::Succeeded);
        assert_eq!(resized.mtu, Some(1400));
        assert_eq!(up, EffectResult::Succeeded);
        assert!(raised.admin);
        assert_eq!(deleted, EffectResult::Succeeded);
        assert!(!missing.ready);
    }
}
