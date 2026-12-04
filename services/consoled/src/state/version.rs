//! Release version from the booted image metadata.

use super::PollState;

pub(super) fn read(poll: &mut PollState) -> String {
    if let Some(version) = poll.version_cache.as_ref() {
        return version.clone();
    }

    let version = medium::version().unwrap_or_default();
    poll.version_cache = Some(version.clone());

    version
}
