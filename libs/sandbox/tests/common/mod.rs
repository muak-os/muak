//! Helpers shared by the spawn, credentials and limits integration tests.

use rustix::process;
use sandbox::credentials::Id;

/// Returns the effective identity of the test process.
#[must_use = "the identity is the value the test policy needs"]
pub(crate) fn identity() -> Id<'static> {
    let uid = process::geteuid().as_raw();
    let gid = process::getegid().as_raw();

    Id::new(uid, gid)
}
