//! Helpers shared by the spawn, credentials and limits integration tests.

use sandbox::credentials::Id;

/// Returns the effective user identifier of the test process.
#[must_use = "the identifier is what a mapping has to point at"]
pub(crate) fn uid() -> u32 {
    // SAFETY: `geteuid` reads process state and dereferences no pointer.
    unsafe { libc::geteuid() }
}

/// Returns the effective group identifier of the test process.
#[must_use = "the identifier is what a mapping has to point at"]
pub(crate) fn gid() -> u32 {
    // SAFETY: `getegid` reads process state and dereferences no pointer.
    unsafe { libc::getegid() }
}

/// Returns the effective identity of the test process.
#[must_use = "the identity is the value the test policy needs"]
pub(crate) fn identity() -> Id<'static> {
    Id::new(uid(), gid())
}
