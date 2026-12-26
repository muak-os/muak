//! Secure boot state wire types.

use serde::{Deserialize, Serialize};

/// Secure boot enablement state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecureBootState {
    /// State could not be determined.
    Unspecified,
    /// Secure boot is disabled.
    Disabled,
    /// Secure boot is enabled.
    Enabled,
    /// Secure boot changes are pending.
    Pending,
}

/// Deviation between secure boot configuration and firmware state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecureBootDeviation {
    /// Deviation could not be determined.
    Unspecified,
    /// No deviation exists.
    None,
    /// Configuration enables secure boot without keys.
    ConfigEnabledNoKeys,
    /// Keys remain after secure boot was disabled.
    KeysRemain,
    /// Secure boot is enforcing while disabled in configuration.
    EnforcingWhileDisabled,
}

/// Reported secure boot state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Secure boot enablement state.
    pub secure_boot: SecureBootState,
    /// Whether setup mode is active.
    pub setup_mode: bool,
    /// Whether secure boot is enabled in configuration.
    pub config_enabled: bool,
    /// Deviation between configuration and firmware.
    pub deviation: SecureBootDeviation,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{SecureBootDeviation, SecureBootState, State};

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    #[test]
    fn security_state_roundtrips_with_exact_enum_names() {
        // ARRANGE
        let states = [
            (SecureBootState::Unspecified, json!("unspecified")),
            (SecureBootState::Disabled, json!("disabled")),
            (SecureBootState::Enabled, json!("enabled")),
            (SecureBootState::Pending, json!("pending")),
        ];
        let deviations = [
            (SecureBootDeviation::Unspecified, json!("unspecified")),
            (SecureBootDeviation::None, json!("none")),
            (
                SecureBootDeviation::ConfigEnabledNoKeys,
                json!("config_enabled_no_keys"),
            ),
            (SecureBootDeviation::KeysRemain, json!("keys_remain")),
            (
                SecureBootDeviation::EnforcingWhileDisabled,
                json!("enforcing_while_disabled"),
            ),
        ];
        let state = State {
            secure_boot: SecureBootState::Enabled,
            setup_mode: false,
            config_enabled: true,
            deviation: SecureBootDeviation::None,
        };

        // ACT
        for (value, expected) in states {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes state"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<SecureBootState>(expected).expect("deserializes state"),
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
                serde_json::from_value::<SecureBootDeviation>(expected)
                    .expect("deserializes deviation"),
                value
            );
        }
        let state_json = serde_json::to_value(&state).expect("serializes security state");
        let with_unknown: State = serde_json::from_value(json!({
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
}
