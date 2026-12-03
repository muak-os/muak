//! Secure Boot install assessment tests over the full state table.

mod common;

#[cfg(test)]
mod tests {
    use secureboot::State;
    use secureboot::assessment::{Intent, Outcome, Verdict, evaluate};
    use secureboot::query::read;
    use secureboot::variables::{PK, SECURE_BOOT, SETUP_MODE};

    use crate::common::Fake;

    fn state(enabled: bool, setup_mode: bool) -> State {
        let mut store = Fake::ready();
        if enabled {
            store = store.with(SECURE_BOOT, vec![1]);
        }
        store = store.with(SETUP_MODE, vec![u8::from(setup_mode)]);
        store = store.with(PK, vec![1]);

        read(&store).expect("read state")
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
