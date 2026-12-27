//! HTTP handler for security queries.

use ::secureboot::{Mismatch, State as FirmwareState, Status as FirmwareStatus};
use api::error::ApiError;
use api::security::{SecureBootDeviation, SecureBootState, State};
use api_http::body::Body;
use firmware::variable::Store;
use hyper::{Response, StatusCode};

use crate::secrets;

pub(super) fn get() -> Result<Response<Body>, ApiError> {
    let store = firmware::system();
    let state = ::secureboot::query::read(&store).map_err(|error| {
        ApiError::internal(format!("Failed to read Secure Boot state: {error}"))
    })?;
    let config_enabled = config::system::host()
        .map_err(|error| ApiError::internal(error.to_string()))?
        .secureboot;
    let ours = platform_key_matches(&store);

    api_http::json::response(StatusCode::OK, &to_state(state, config_enabled, ours))
}

fn platform_key_matches<S: Store>(store: &S) -> bool {
    let Ok(certificate) = std::fs::read(secrets::secureboot_dir().join("pk.der")) else {
        return false;
    };

    ::secureboot::query::platform_key_matches(store, &certificate).unwrap_or(false)
}

const fn to_state(state: FirmwareState, config_enabled: bool, ours: bool) -> State {
    State {
        secure_boot: status_value(state, ours),
        setup_mode: state.setup_mode,
        config_enabled,
        deviation: deviation_value(config_enabled, state, ours),
    }
}

const fn status_value(state: FirmwareState, ours: bool) -> SecureBootState {
    match ::secureboot::status(&state, ours) {
        FirmwareStatus::Enabled => SecureBootState::Enabled,
        FirmwareStatus::Pending => SecureBootState::Pending,
        FirmwareStatus::Disabled => SecureBootState::Disabled,
    }
}

const fn deviation_value(
    config_enabled: bool,
    state: FirmwareState,
    ours: bool,
) -> SecureBootDeviation {
    match ::secureboot::mismatch(config_enabled, &state, ours) {
        None => SecureBootDeviation::None,
        Some(Mismatch::NotEnrolled) => SecureBootDeviation::ConfigEnabledNoKeys,
        Some(Mismatch::KeysRemain) => SecureBootDeviation::KeysRemain,
        Some(Mismatch::EnforcingWhileDisabled) => SecureBootDeviation::EnforcingWhileDisabled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_reports_firmware_state_and_intent() {
        // ARRANGE
        let state = FirmwareState {
            enabled: false,
            setup_mode: true,
            pk_present: false,
        };

        // ACT
        let state = to_state(state, true, false);

        // ASSERT
        assert_eq!(state.secure_boot, SecureBootState::Disabled);
        assert!(state.setup_mode);
        assert!(state.config_enabled);
        assert_eq!(state.deviation, SecureBootDeviation::ConfigEnabledNoKeys);
    }

    #[test]
    fn state_has_no_deviation_when_intent_matches() {
        // ARRANGE
        let firmware = FirmwareState {
            enabled: true,
            setup_mode: false,
            pk_present: true,
        };

        // ACT
        let state = to_state(firmware, true, true);

        // ASSERT
        assert_eq!(state.secure_boot, SecureBootState::Enabled);
        assert_eq!(state.deviation, SecureBootDeviation::None);
    }

    #[test]
    fn state_reports_pending_and_leftover_keys() {
        // ARRANGE
        let firmware = FirmwareState {
            enabled: false,
            setup_mode: false,
            pk_present: true,
        };

        // ACT
        let state = to_state(firmware, false, true);

        // ASSERT
        assert_eq!(state.secure_boot, SecureBootState::Pending);
        assert_eq!(state.deviation, SecureBootDeviation::KeysRemain);
    }

    #[test]
    fn state_ignores_foreign_pending_keys() {
        // ARRANGE
        let firmware = FirmwareState {
            enabled: false,
            setup_mode: false,
            pk_present: true,
        };

        // ACT
        let state = to_state(firmware, false, false);

        // ASSERT
        assert_eq!(state.secure_boot, SecureBootState::Disabled);
        assert_eq!(state.deviation, SecureBootDeviation::None);
    }
}
