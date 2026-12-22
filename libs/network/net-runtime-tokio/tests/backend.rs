//! Tokio backend construction, clock, entropy, and datagram tests.

#[cfg(test)]
mod backend {
    use core::time::Duration;
    use std::io;
    use std::time::SystemTime;

    use ip_method::{SocketKind, SocketSlot, SocketSpec};
    use net_runtime::error::RuntimeError;
    use net_runtime_tokio::Tokio;
    use netmodel::{LinkId, Name};
    use tokio::time::timeout;

    fn spec(kind: SocketKind, bind: core::net::SocketAddr) -> SocketSpec {
        SocketSpec {
            slot: SocketSlot::Primary,
            kind,
            link: Name::new("lo").expect("loopback name is valid"),
            bind: Some(bind),
            peer: Some(bind),
        }
    }

    fn free_loopback_address() -> core::net::SocketAddr {
        let probe = std::net::UdpSocket::bind("127.0.0.1:0").expect("probe socket");

        probe.local_addr().expect("probe address")
    }

    fn is_privileged(error: &RuntimeError) -> bool {
        matches!(
            error,
            RuntimeError::Io(source) if source.kind() == io::ErrorKind::PermissionDenied
        )
    }

    fn is_not_found(result: &net_runtime::error::Result<()>) -> bool {
        matches!(result, Err(RuntimeError::Io(error)) if error.kind() == io::ErrorKind::NotFound)
    }

    fn assert_not_found(results: [net_runtime::error::Result<()>; 3]) {
        for result in results {
            assert!(is_not_found(&result));
        }
    }

    fn dummy_available(result: net_runtime::error::Result<()>) -> bool {
        match result {
            Ok(()) => true,
            Err(error) => {
                assert!(
                    is_privileged(&error),
                    "dummy link should be created: {error}"
                );
                eprintln!("skipping privileged link lifecycle test: {error}");
                false
            }
        }
    }

    #[tokio::test]
    async fn accessors_return_the_backend() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let this = core::ptr::from_ref(&runtime);

        // ACT
        let address = core::ptr::from_ref(net_runtime::Runtime::address(&runtime));
        let clock = core::ptr::from_ref(net_runtime::Runtime::clock(&runtime));
        let entropy = core::ptr::from_ref(net_runtime::Runtime::entropy(&runtime));
        let events = core::ptr::from_ref(net_runtime::Runtime::events(&runtime));
        let icmpv6 = core::ptr::from_ref(net_runtime::Runtime::icmpv6(&runtime));
        let link = core::ptr::from_ref(net_runtime::Runtime::link(&runtime));
        let packet = core::ptr::from_ref(net_runtime::Runtime::packet(&runtime));
        let route = core::ptr::from_ref(net_runtime::Runtime::route(&runtime));
        let udp = core::ptr::from_ref(net_runtime::Runtime::udp(&runtime));

        // ASSERT
        assert!(core::ptr::eq(address, this));
        assert!(core::ptr::eq(clock, this));
        assert!(core::ptr::eq(entropy, this));
        assert!(core::ptr::eq(events, this));
        assert!(core::ptr::eq(icmpv6, this));
        assert!(core::ptr::eq(link, this));
        assert!(core::ptr::eq(packet, this));
        assert!(core::ptr::eq(route, this));
        assert!(core::ptr::eq(udp, this));
    }

    #[tokio::test]
    async fn clock_reports_monotonic_and_wall_time() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");

        // ACT
        let first = net_runtime::Clock::now(&runtime);
        let second = net_runtime::Clock::now(&runtime);
        let wall = net_runtime::Clock::wall_now(&runtime);

        // ASSERT
        assert!(second >= first);
        assert!(wall > SystemTime::UNIX_EPOCH);
    }

    #[tokio::test]
    async fn entropy_fills_distinct_buffers() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let mut first = [0_u8; 32];
        let mut second = [0_u8; 32];

        // ACT
        net_runtime::Entropy::fill(&runtime, &mut first);
        net_runtime::Entropy::fill(&runtime, &mut second);

        // ASSERT
        assert_ne!(first, second);
        assert!(first.iter().any(|byte| *byte != 0));
    }

    #[tokio::test]
    async fn udp_loopback_send_and_receive() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let address = free_loopback_address();
        let spec = spec(SocketKind::Udp, address);
        let id = net_runtime::Udp::open(&runtime, &spec)
            .await
            .expect("udp socket should open");

        // ACT
        let sent = net_runtime::Udp::send(&runtime, id, b"ping")
            .await
            .expect("udp send should succeed");
        let mut buffer = [0_u8; 16];
        let received = timeout(
            Duration::from_secs(2),
            net_runtime::Udp::recv(&runtime, id, &mut buffer),
        )
        .await
        .expect("udp receive should not time out")
        .expect("udp receive should succeed");
        net_runtime::Udp::close(&runtime, id)
            .await
            .expect("udp socket should close");

        // ASSERT
        assert_eq!(sent, 4);
        assert_eq!(&buffer[..received], b"ping");
    }

    #[tokio::test]
    async fn link_reports_the_loopback() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let name = Name::new("lo").expect("loopback name is valid");

        // ACT
        let link = net_runtime::Link::link(&runtime, &name)
            .await
            .expect("link query should succeed")
            .expect("loopback should exist");

        // ASSERT
        assert_eq!(link.name, name);
        assert_eq!(LinkId::new(link.id.get()), link.id);
        assert_eq!(link.kind, netmodel::LinkKind::Loopback);
    }

    #[tokio::test]
    async fn link_skips_a_missing_link() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let name = Name::new("nomissing0").expect("missing name is valid");

        // ACT
        let link = net_runtime::Link::link(&runtime, &name)
            .await
            .expect("link query should succeed");

        // ASSERT
        assert!(link.is_none());
    }

    #[tokio::test]
    async fn repeated_missing_link_queries_stay_not_found() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let name = Name::new("nomissing0").expect("missing name is valid");

        // ACT
        let first = net_runtime::Link::link(&runtime, &name)
            .await
            .expect("link query should succeed");
        let second = net_runtime::Link::link(&runtime, &name)
            .await
            .expect("link query should succeed");
        let mtu = net_runtime::Link::set_mtu(&runtime, &name, 1400).await;

        // ASSERT
        assert!(first.is_none());
        assert!(second.is_none());
        assert!(matches!(
            mtu,
            Err(RuntimeError::Io(error)) if error.kind() == io::ErrorKind::NotFound
        ));
    }

    #[tokio::test]
    async fn delete_skips_a_missing_link() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let name = Name::new("missing0").expect("missing name is valid");

        // ACT
        let result = net_runtime::Link::delete(&runtime, &name).await;

        // ASSERT
        assert!(result.is_ok(), "deleting a missing link should succeed");
    }

    #[tokio::test]
    async fn set_mtu_rejects_a_missing_link() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let name = Name::new("missing0").expect("missing name is valid");

        // ACT
        let result = net_runtime::Link::set_mtu(&runtime, &name, 1400).await;

        // ASSERT
        assert!(matches!(
            result,
            Err(RuntimeError::Io(error)) if error.kind() == io::ErrorKind::NotFound
        ));
    }

    #[test]
    fn deleted_link_is_not_served_from_the_index_cache() {
        // ARRANGE
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime builds");
        let backend = runtime
            .block_on(async { Tokio::new() })
            .expect("runtime should open");
        let name = Name::new("muakdummy0").expect("dummy name is valid");
        let created = runtime.block_on(net_runtime::Link::ensure_link(
            &backend,
            &name,
            netmodel::LinkSpec::Dummy,
        ));
        if !dummy_available(created) {
            return;
        }
        runtime
            .block_on(net_runtime::Link::set_mtu(&backend, &name, 1400))
            .expect("mtu should be set on the live dummy");
        let address = netmodel::Address {
            address: "192.0.2.1".parse().expect("address parses"),
            prefix_len: 24,
        };

        // ACT
        runtime
            .block_on(net_runtime::Link::delete(&backend, &name))
            .expect("dummy should be deleted");
        let mtu = runtime.block_on(net_runtime::Link::set_mtu(&backend, &name, 1400));
        let removed = runtime.block_on(net_runtime::Address::remove(&backend, &name, address));

        // ASSERT
        assert!(is_not_found(&mtu));
        assert!(is_not_found(&removed));
    }

    #[tokio::test]
    async fn repeated_missing_address_and_route_operations_stay_not_found() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let name = Name::new("nomissing0").expect("missing name is valid");
        let address = netmodel::Address {
            address: "192.0.2.1".parse().expect("address parses"),
            prefix_len: 24,
        };
        let gateway = "192.0.2.1".parse().expect("gateway parses");

        // ACT
        let first = net_runtime::Address::remove(&runtime, &name, address).await;
        let second = net_runtime::Address::remove(&runtime, &name, address).await;
        let route = net_runtime::Route::remove_default(&runtime, &name, gateway).await;

        // ASSERT
        assert_not_found([first, second, route]);
    }

    #[tokio::test]
    async fn packet_rejects_a_datagram_specification() {
        // ARRANGE
        let runtime = Tokio::new().expect("runtime should open");
        let spec = spec(SocketKind::Udp, free_loopback_address());

        // ACT
        let result = net_runtime::Packet::open(&runtime, &spec).await;

        // ASSERT
        assert!(matches!(
            result,
            Err(RuntimeError::Io(error)) if error.kind() == io::ErrorKind::InvalidInput
        ));
    }
}
