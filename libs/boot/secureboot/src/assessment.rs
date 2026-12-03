//! Comparison of the firmware state with the requested Secure Boot intent.

use crate::State;

/// Secure Boot intent requested by configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// Secure Boot is not requested.
    Disabled,
    /// Secure Boot enforcement and key enrollment are requested.
    Enabled,
}

impl Intent {
    /// Maps the `secureboot` configuration flag to an intent.
    #[must_use = "callers must branch on the requested intent"]
    pub const fn from_enabled(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// Result of comparing one firmware signal with the intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Firmware agrees with the requested intent.
    Passed,
    /// Firmware enforces Secure Boot while the configuration disables it.
    EnforcingWhileDisabled,
    /// Firmware is in User Mode, so keys cannot be enrolled.
    NotInSetupMode,
}

impl Outcome {
    /// Returns whether the outcome allows an install to continue.
    #[must_use = "callers must branch on whether the check passed"]
    pub const fn passed(self) -> bool {
        matches!(self, Self::Passed)
    }
}

/// Verdict of the firmware state against the requested intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Secure Boot state could not be read from firmware.
    Unreadable,
    /// Secure Boot state was read and compared with the intent.
    Evaluated {
        /// Enforcement check outcome.
        enforcement: Outcome,
        /// Setup Mode check outcome.
        setup_mode: Outcome,
    },
}

/// Evaluates the firmware state against the requested intent.
///
/// A missing state means firmware could not be read, which never passes.
#[must_use = "callers must branch on the evaluated state"]
pub const fn evaluate(intent: Intent, state: Option<&State>) -> Verdict {
    let Some(state) = state else {
        return Verdict::Unreadable;
    };

    match intent {
        Intent::Enabled => Verdict::Evaluated {
            enforcement: Outcome::Passed,
            setup_mode: if state.setup_mode {
                Outcome::Passed
            } else {
                Outcome::NotInSetupMode
            },
        },
        Intent::Disabled => Verdict::Evaluated {
            enforcement: if state.enabled {
                Outcome::EnforcingWhileDisabled
            } else {
                Outcome::Passed
            },
            setup_mode: Outcome::Passed,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Intent, Outcome, Verdict, evaluate};
    use crate::State;

    fn state(enabled: bool, setup_mode: bool) -> State {
        State {
            enabled,
            setup_mode,
            pk_present: true,
        }
    }

    const fn enabled_verdict(setup_mode: bool) -> Verdict {
        let setup_mode = if setup_mode {
            Outcome::Passed
        } else {
            Outcome::NotInSetupMode
        };
        Verdict::Evaluated {
            enforcement: Outcome::Passed,
            setup_mode,
        }
    }

    const fn disabled_verdict(enabled: bool) -> Verdict {
        let enforcement = if enabled {
            Outcome::EnforcingWhileDisabled
        } else {
            Outcome::Passed
        };
        Verdict::Evaluated {
            enforcement,
            setup_mode: Outcome::Passed,
        }
    }

    #[test]
    fn evaluate_matches_the_intent_table() {
        // ARRANGE
        let cases = [(false, false), (false, true), (true, false), (true, true)];

        // ACT & ASSERT
        for (enabled, setup_mode) in cases {
            let state = state(enabled, setup_mode);
            assert_eq!(
                evaluate(Intent::Enabled, Some(&state)),
                enabled_verdict(setup_mode),
                "Enabled intent with enabled={enabled} setup_mode={setup_mode}"
            );
            assert_eq!(
                evaluate(Intent::Disabled, Some(&state)),
                disabled_verdict(enabled),
                "Disabled intent with enabled={enabled} setup_mode={setup_mode}"
            );
        }
    }

    #[test]
    fn evaluate_reports_unreadable_state_for_both_intents() {
        // ARRANGE & ACT
        let enabled = evaluate(Intent::Enabled, None);
        let disabled = evaluate(Intent::Disabled, None);

        // ASSERT
        assert_eq!(enabled, Verdict::Unreadable);
        assert_eq!(disabled, Verdict::Unreadable);
    }
}
