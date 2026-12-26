//! Helpers shared by the spawn, credentials and limits integration tests.

use sandbox::credentials::Id;

/// Returns the effective identity of the test process.
#[must_use = "the identity is the value the test policy needs"]
pub(crate) fn identity() -> Id<'static> {
    let uid = rustix::process::geteuid().as_raw();
    let gid = rustix::process::getegid().as_raw();

    Id::new(uid, gid)
}
