mod common;

#[cfg(test)]
mod tests {
    use api::{auth, log, security, service, version};
    use serde_json::json;

    use crate::common::roundtrip;

    #[test]
    fn auth_requests_roundtrip_and_reject_unknown_fields() {
        // ARRANGE
        let submit = auth::SubmitCsrRequest {
            csr_pem: "csr".to_owned(),
        };
        let approve = auth::ApproveCsrRequest {
            permissions: vec!["admin".to_owned()],
        };

        // ACT
        let submit_json = serde_json::to_value(&submit).expect("serializes submit request");
        let approve_json = serde_json::to_value(&approve).expect("serializes approve request");
        let unknown_submit = serde_json::from_value::<auth::SubmitCsrRequest>(json!({
            "csr_pem": "csr",
            "extra": true
        }));
        let unknown_approve = serde_json::from_value::<auth::ApproveCsrRequest>(json!({
            "permissions": [],
            "extra": true
        }));
        let missing_submit = serde_json::from_value::<auth::SubmitCsrRequest>(json!({}));
        let missing_approve = serde_json::from_value::<auth::ApproveCsrRequest>(json!({}));

        // ASSERT
        assert_eq!(submit_json, json!({"csr_pem": "csr"}));
        assert_eq!(approve_json, json!({"permissions": ["admin"]}));
        assert!(unknown_submit.is_err(), "unknown submit field rejected");
        assert!(unknown_approve.is_err(), "unknown approve field rejected");
        assert!(missing_submit.is_err(), "missing csr_pem rejected");
        assert!(missing_approve.is_err(), "missing permissions rejected");
        roundtrip(&submit);
        roundtrip(&approve);
    }

    #[test]
    fn auth_responses_roundtrip_and_ignore_unknown_fields() {
        // ARRANGE
        let submit = auth::SubmitCsrResponse {
            fingerprint: "aa:bb".to_owned(),
        };
        let pending_csr = auth::PendingCsr {
            fingerprint: "aa:bb".to_owned(),
            submitted_at: "2026-01-01T00:00:00Z".to_owned(),
        };
        let pending = auth::PendingCsrs {
            csrs: vec![pending_csr],
        };
        let approve = auth::ApproveCsrResponse {
            cert_pem: "cert".to_owned(),
        };
        let user = auth::User {
            fingerprint: "aa:bb".to_owned(),
            permissions: vec!["admin".to_owned(), "vm:read".to_owned()],
        };
        let users = auth::Users {
            users: vec![user],
            revoked_fingerprints: vec!["cc:dd".to_owned()],
        };

        // ACT
        let submit_json = serde_json::to_value(&submit).expect("serializes submit response");
        let pending_json = serde_json::to_value(&pending).expect("serializes pending csrs");
        let users_json = serde_json::to_value(&users).expect("serializes users");
        let with_unknown: auth::Users = serde_json::from_value(json!({
            "users": [{"fingerprint": "x", "permissions": [], "future": 1_i32}],
            "revoked_fingerprints": [],
            "extra": "ignored"
        }))
        .expect("ignores unknown response fields");

        // ASSERT
        assert_eq!(submit_json, json!({"fingerprint": "aa:bb"}));
        assert_eq!(
            pending_json,
            json!({"csrs": [{"fingerprint": "aa:bb", "submitted_at": "2026-01-01T00:00:00Z"}]})
        );
        assert_eq!(
            users_json,
            json!({
                "users": [{"fingerprint": "aa:bb", "permissions": ["admin", "vm:read"]}],
                "revoked_fingerprints": ["cc:dd"]
            })
        );
        assert_eq!(with_unknown.users.len(), 1);
        roundtrip(&submit);
        roundtrip(&pending);
        roundtrip(&approve);
        roundtrip(&users);
    }

    #[test]
    fn csr_state_tagged_json_is_exact() {
        // ARRANGE
        let cases = [
            (auth::CsrState::Pending, json!({"status": "pending"})),
            (
                auth::CsrState::Approved {
                    cert_pem: "cert".to_owned(),
                    ca_pem: "ca".to_owned(),
                    server_name: "server".to_owned(),
                },
                json!({
                    "status": "approved",
                    "cert_pem": "cert",
                    "ca_pem": "ca",
                    "server_name": "server"
                }),
            ),
            (auth::CsrState::Rejected, json!({"status": "rejected"})),
            (auth::CsrState::NotFound, json!({"status": "not_found"})),
        ];

        // ACT
        for (state, expected) in cases {
            let serialized = serde_json::to_value(&state).expect("serializes csr state");
            let decoded: auth::CsrState =
                serde_json::from_value(expected.clone()).expect("deserializes csr state");
            // ASSERT
            assert_eq!(serialized, expected);
            assert_eq!(decoded, state);
        }
    }

    #[test]
    fn log_types_roundtrip_with_snake_case_fields() {
        // ARRANGE
        let entry = log::Entry {
            timestamp: 42_u64,
            service: "kernel".to_owned(),
            stream: log::Stream::Stderr,
            message: "hello".to_owned(),
            level: log::Level::Warn,
        };
        let entries = log::Entries {
            entries: vec![entry.clone()],
        };

        // ACT
        let entry_json = serde_json::to_value(&entry).expect("serializes entry");
        let entries_json = serde_json::to_value(&entries).expect("serializes entries");
        let with_unknown: log::Entries = serde_json::from_value(json!({
            "entries": [{
                "timestamp": 42_u64,
                "service": "kernel",
                "stream": "stderr",
                "message": "hello",
                "level": "warn",
                "future": true
            }],
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(
            entry_json,
            json!({
                "timestamp": 42_u64,
                "service": "kernel",
                "stream": "stderr",
                "message": "hello",
                "level": "warn"
            })
        );
        assert_eq!(
            entries_json,
            json!({
                "entries": [{
                    "timestamp": 42_u64,
                    "service": "kernel",
                    "stream": "stderr",
                    "message": "hello",
                    "level": "warn"
                }]
            })
        );
        assert_eq!(with_unknown.entries.len(), 1);
        roundtrip(&entry);
        roundtrip(&entries);
    }

    #[test]
    fn log_enums_use_snake_case_names() {
        // ARRANGE
        let streams = [
            (log::Stream::Stdout, json!("stdout")),
            (log::Stream::Stderr, json!("stderr")),
        ];
        let levels = [
            (log::Level::Error, json!("error")),
            (log::Level::Warn, json!("warn")),
            (log::Level::Info, json!("info")),
            (log::Level::Debug, json!("debug")),
        ];

        // ACT
        for (stream, expected) in streams {
            // ASSERT
            assert_eq!(
                serde_json::to_value(stream).expect("serializes stream"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<log::Stream>(expected).expect("deserializes stream"),
                stream
            );
        }
        for (level, expected) in levels {
            // ASSERT
            assert_eq!(
                serde_json::to_value(level).expect("serializes level"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<log::Level>(expected).expect("deserializes level"),
                level
            );
        }
    }

    #[test]
    fn security_state_roundtrips_with_exact_enum_names() {
        // ARRANGE
        let states = [
            (security::SecureBootState::Unspecified, json!("unspecified")),
            (security::SecureBootState::Disabled, json!("disabled")),
            (security::SecureBootState::Enabled, json!("enabled")),
            (security::SecureBootState::Pending, json!("pending")),
        ];
        let deviations = [
            (
                security::SecureBootDeviation::Unspecified,
                json!("unspecified"),
            ),
            (security::SecureBootDeviation::None, json!("none")),
            (
                security::SecureBootDeviation::ConfigEnabledNoKeys,
                json!("config_enabled_no_keys"),
            ),
            (
                security::SecureBootDeviation::KeysRemain,
                json!("keys_remain"),
            ),
            (
                security::SecureBootDeviation::EnforcingWhileDisabled,
                json!("enforcing_while_disabled"),
            ),
        ];
        let state = security::State {
            secure_boot: security::SecureBootState::Enabled,
            setup_mode: false,
            config_enabled: true,
            deviation: security::SecureBootDeviation::None,
        };

        // ACT
        for (value, expected) in states {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes state"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<security::SecureBootState>(expected)
                    .expect("deserializes state"),
                value
            );
        }
        for (value, expected) in deviations {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes deviation"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<security::SecureBootDeviation>(expected)
                    .expect("deserializes deviation"),
                value
            );
        }
        let state_json = serde_json::to_value(&state).expect("serializes security state");
        let with_unknown: security::State = serde_json::from_value(json!({
            "secure_boot": "enabled",
            "setup_mode": false,
            "config_enabled": true,
            "deviation": "none",
            "future": 1_i32
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(
            state_json,
            json!({
                "secure_boot": "enabled",
                "setup_mode": false,
                "config_enabled": true,
                "deviation": "none"
            })
        );
        assert_eq!(with_unknown, state);
        roundtrip(&state);
    }

    #[test]
    fn service_types_roundtrip_and_accept_optional_absent_or_null() {
        // ARRANGE
        let full = service::State {
            name: "granola".to_owned(),
            status: service::Status::Ready,
            restarts: 2_u32,
            pid: Some(123_i32),
            health: Some(service::Health::Healthy),
            last_message: Some("ready".to_owned()),
        };
        let list = service::List {
            states: vec![full.clone()],
        };

        // ACT
        let present = serde_json::from_value::<service::State>(json!({
            "name": "granola",
            "status": "ready",
            "restarts": 2_u32,
            "pid": 123_i32,
            "health": "healthy",
            "last_message": "ready",
            "future": true
        }))
        .expect("deserializes present optionals");
        let absent = serde_json::from_value::<service::State>(json!({
            "name": "granola",
            "status": "ready",
            "restarts": 2_u32
        }))
        .expect("deserializes absent optionals");
        let null = serde_json::from_value::<service::State>(json!({
            "name": "granola",
            "status": "ready",
            "restarts": 2_u32,
            "pid": null,
            "health": null,
            "last_message": null
        }))
        .expect("deserializes null optionals");
        let list_json = serde_json::to_value(&list).expect("serializes service list");
        let with_unknown: service::List = serde_json::from_value(json!({
            "states": [{
                "name": "granola",
                "status": "ready",
                "restarts": 2_u32,
                "pid": 123_i32,
                "health": "healthy",
                "last_message": "ready"
            }],
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(present, full);
        assert_eq!(
            absent,
            service::State {
                name: "granola".to_owned(),
                status: service::Status::Ready,
                restarts: 2_u32,
                pid: None,
                health: None,
                last_message: None,
            }
        );
        assert_eq!(null, absent);
        assert_eq!(
            list_json,
            json!({
                "states": [{
                    "name": "granola",
                    "status": "ready",
                    "restarts": 2_u32,
                    "pid": 123_i32,
                    "health": "healthy",
                    "last_message": "ready"
                }]
            })
        );
        assert_eq!(with_unknown.states.len(), 1);
        roundtrip(&full);
        roundtrip(&list);
    }

    #[test]
    fn service_enums_use_snake_case_names() {
        // ARRANGE
        let health = [
            (service::Health::Healthy, json!("healthy")),
            (service::Health::Degraded, json!("degraded")),
            (service::Health::Unhealthy, json!("unhealthy")),
        ];
        let status = [
            (service::Status::Pending, json!("pending")),
            (service::Status::Starting, json!("starting")),
            (service::Status::Ready, json!("ready")),
            (service::Status::Degraded, json!("degraded")),
            (service::Status::Stopping, json!("stopping")),
            (service::Status::Failed, json!("failed")),
        ];

        // ACT
        for (value, expected) in health {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes health"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<service::Health>(expected).expect("deserializes health"),
                value
            );
        }
        for (value, expected) in status {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes status"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<service::Status>(expected).expect("deserializes status"),
                value
            );
        }
    }

    #[test]
    fn version_info_roundtrips_and_ignores_unknown_fields() {
        // ARRANGE
        let info = version::Info {
            version: "1.2.3".to_owned(),
        };

        // ACT
        let json_value = serde_json::to_value(&info).expect("serializes version info");
        let with_unknown: version::Info = serde_json::from_value(json!({
            "version": "1.2.3",
            "build": "abc"
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(json_value, json!({"version": "1.2.3"}));
        assert_eq!(with_unknown, info);
        roundtrip(&info);
    }
}
