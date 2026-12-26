use api::vm::{Hypervisor, State};

/// Converts a VM state to a display string.
pub(crate) const fn vm_state_to_string(state: State) -> &'static str {
    match state {
        State::Unspecified => "unknown",
        State::Created => "created",
        State::Starting => "starting",
        State::Running => "running",
        State::Stopping => "stopping",
        State::Stopped => "stopped",
        State::Failed => "failed",
    }
}

/// Converts a hypervisor to a display string.
pub(crate) const fn hypervisor_to_string(hypervisor: Hypervisor) -> &'static str {
    match hypervisor {
        Hypervisor::Unspecified => "unknown",
        Hypervisor::Firecracker => "firecracker",
        Hypervisor::CloudHypervisor => "cloud-hypervisor",
        Hypervisor::Qemu => "qemu",
    }
}

#[cfg(test)]
mod tests {
    use api::vm::{Hypervisor, State};

    use super::*;

    #[test]
    fn vm_states_display_expected_names() {
        // ARRANGE
        let cases = [
            (State::Unspecified, "unknown"),
            (State::Created, "created"),
            (State::Starting, "starting"),
            (State::Running, "running"),
            (State::Stopping, "stopping"),
            (State::Stopped, "stopped"),
            (State::Failed, "failed"),
        ];

        // ACT & ASSERT
        for (state, expected) in cases {
            assert_eq!(vm_state_to_string(state), expected);
        }
    }

    #[test]
    fn hypervisors_display_expected_names() {
        // ARRANGE
        let cases = [
            (Hypervisor::Unspecified, "unknown"),
            (Hypervisor::Firecracker, "firecracker"),
            (Hypervisor::CloudHypervisor, "cloud-hypervisor"),
            (Hypervisor::Qemu, "qemu"),
        ];

        // ACT & ASSERT
        for (hypervisor, expected) in cases {
            assert_eq!(hypervisor_to_string(hypervisor), expected);
        }
    }
}
