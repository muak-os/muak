use api::log::Level;
use api::service::{Health, Status};
use api::vm::{Hypervisor, State};

#[cfg(test)]
mod tests {
    use super::{Health, Hypervisor, Level, State, Status};

    #[test]
    fn level_try_from_maps_syslog_priorities() {
        // ARRANGE
        let cases = [
            (0_u8, Level::Error),
            (1_u8, Level::Error),
            (2_u8, Level::Error),
            (3_u8, Level::Error),
            (4_u8, Level::Warn),
            (5_u8, Level::Info),
            (6_u8, Level::Info),
            (7_u8, Level::Debug),
        ];

        // ACT
        let converted: Vec<Result<Level, u8>> = cases
            .iter()
            .copied()
            .map(|(number, _)| Level::try_from(number))
            .collect();
        let out_of_range = [Level::try_from(8_u8), Level::try_from(255_u8)];

        // ASSERT
        for ((_, expected), result) in cases.into_iter().zip(converted) {
            assert_eq!(result, Ok(expected));
        }
        assert_eq!(out_of_range, [Err(8_u8), Err(255_u8)]);
    }

    #[test]
    fn level_ordering_ascends_from_error_to_debug() {
        // ARRANGE
        let levels = [Level::Error, Level::Warn, Level::Info, Level::Debug];

        // ACT
        let ascending = levels
            .iter()
            .zip(levels.iter().skip(1))
            .all(|(lower, higher)| lower < higher);

        // ASSERT
        assert!(ascending, "levels should ascend from Error to Debug");
    }

    #[test]
    fn health_as_str_and_from_str_roundtrip() {
        // ARRANGE
        let cases = [
            (Health::Healthy, "healthy"),
            (Health::Degraded, "degraded"),
            (Health::Unhealthy, "unhealthy"),
        ];

        // ACT
        let rendered: Vec<&str> = cases.iter().map(|pair| pair.0.as_str()).collect();
        let parsed: Vec<Result<Health, ()>> =
            cases.iter().map(|pair| pair.1.parse::<Health>()).collect();
        let rejected = "unknown".parse::<Health>();

        // ASSERT
        let expected: Vec<&str> = cases.iter().map(|pair| pair.1).collect();
        assert_eq!(rendered, expected);
        for ((health, _), result) in cases.iter().copied().zip(parsed) {
            assert_eq!(result, Ok(health));
        }
        assert_eq!(rejected, Err(()));
    }

    #[test]
    fn status_display_maps_every_variant() {
        // ARRANGE
        let cases = [
            (Status::Pending, "pending"),
            (Status::Starting, "starting"),
            (Status::Ready, "ready"),
            (Status::Degraded, "degraded"),
            (Status::Stopping, "stopping"),
            (Status::Failed, "failed"),
        ];

        // ACT
        let rendered: Vec<String> = cases.iter().map(|pair| pair.0.to_string()).collect();

        // ASSERT
        let expected: Vec<String> = cases.iter().map(|pair| pair.1.to_owned()).collect();
        assert_eq!(rendered, expected);
    }

    #[test]
    fn vm_hypervisor_discriminants_match_legacy_proto_values() {
        // ARRANGE
        let cases = [
            (Hypervisor::Unspecified, 0_i32),
            (Hypervisor::Firecracker, 1_i32),
            (Hypervisor::CloudHypervisor, 2_i32),
            (Hypervisor::Qemu, 3_i32),
        ];

        // ACT
        for (value, expected) in cases {
            let converted: i32 = value.into();
            let parsed = Hypervisor::try_from(expected);
            // ASSERT
            assert_eq!(converted, expected);
            assert_eq!(parsed, Ok(value));
        }
        assert_eq!(Hypervisor::try_from(4_i32), Err(4_i32));
        assert_eq!(Hypervisor::try_from(-1_i32), Err(-1_i32));
    }

    #[test]
    fn vm_state_discriminants_match_legacy_proto_values() {
        // ARRANGE
        let cases = [
            (State::Unspecified, 0_i32),
            (State::Created, 1_i32),
            (State::Starting, 2_i32),
            (State::Running, 3_i32),
            (State::Stopping, 4_i32),
            (State::Stopped, 5_i32),
            (State::Failed, 6_i32),
        ];

        // ACT
        for (value, expected) in cases {
            let converted: i32 = value.into();
            let parsed = State::try_from(expected);
            // ASSERT
            assert_eq!(converted, expected);
            assert_eq!(parsed, Ok(value));
        }
        assert_eq!(State::try_from(7_i32), Err(7_i32));
        assert_eq!(State::try_from(-1_i32), Err(-1_i32));
    }

    #[test]
    fn marker_request_types_serialize_as_empty_markers() {
        // ARRANGE
        fn assert_marker<T: Clone + PartialEq + serde::Serialize + serde::de::DeserializeOwned>() {}
        assert_marker::<api::vm::StartRequest>();
        assert_marker::<api::vm::DeleteRequest>();
        assert_marker::<api::vm::GetRequest>();
        let start = api::vm::StartRequest;
        let delete = api::vm::DeleteRequest;
        let get = api::vm::GetRequest;

        // ACT
        let start_json = serde_json::to_string(&start).expect("serializes start marker");
        let delete_json = serde_json::to_string(&delete).expect("serializes delete marker");
        let get_json = serde_json::to_string(&get).expect("serializes get marker");
        let roundtrip: api::vm::StartRequest =
            serde_json::from_str("null").expect("deserializes start marker");

        // ASSERT
        assert_eq!(start_json, "null");
        assert_eq!(delete_json, "null");
        assert_eq!(get_json, "null");
        assert_eq!(roundtrip, start);
    }
}
