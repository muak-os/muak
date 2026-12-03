//! Secure Boot install assessment tests over the full posture table.

mod common;

#[cfg(test)]
mod tests {
    use secureboot::posture::{self, PK, SECURE_BOOT, SETUP_MODE, State};
    use secureboot::{Assessment, Intent, Outcome};

    use crate::common::Fake;

    fn state(enabled: bool, setup_mode: bool) -> State {
        let mut store = Fake::ready();
        if enabled {
            store = store.with(SECURE_BOOT, vec![1]);
        }
        store = store.with(SETUP_MODE, vec![u8::from(setup_mode)]);
        store = store.with(PK, vec![1]);

        posture::read(&store).expect("read state")
    }

    const fn enabled_assessment(setup_mode: bool) -> Assessment {
        let setup_mode = if setup_mode {
            Outcome::Passed
        } else {
            Outcome::NotInSetupMode
        };
        Assessment::Evaluated {
            enforcement: Outcome::Passed,
            setup_mode,
        }
    }

    const fn disabled_assessment(enabled: bool) -> Assessment {
        let enforcement = if enabled {
            Outcome::EnforcingWhileDisabled
        } else {
            Outcome::Passed
        };
        Assessment::Evaluated {
            enforcement,
            setup_mode: Outcome::Passed,
        }
    }

    #[test]
    fn assess_matches_the_intent_table() {
        // ARRANGE
        let cases = [(false, false), (false, true), (true, false), (true, true)];

        // ACT & ASSERT
        for (enabled, setup_mode) in cases {
            let state = state(enabled, setup_mode);
            assert_eq!(
                secureboot::assess(Intent::Enabled, Some(&state)),
                enabled_assessment(setup_mode),
                "Enabled intent with enabled={enabled} setup_mode={setup_mode}"
            );
            assert_eq!(
                secureboot::assess(Intent::Disabled, Some(&state)),
                disabled_assessment(enabled),
                "Disabled intent with enabled={enabled} setup_mode={setup_mode}"
            );
        }
    }

    #[test]
    fn assess_reports_unreadable_state_for_both_intents() {
        // ARRANGE & ACT
        let enabled = secureboot::assess(Intent::Enabled, None);
        let disabled = secureboot::assess(Intent::Disabled, None);

        // ASSERT
        assert_eq!(enabled, Assessment::Unreadable);
        assert_eq!(disabled, Assessment::Unreadable);
    }
}
