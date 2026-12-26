//! Credential, capability and no-new-privs syscalls.

#[cfg(feature = "caps")]
use rustix::thread::{CapabilitySet, CapabilitySets};
use rustix::thread::{Gid, Uid};

#[cfg(feature = "caps")]
use crate::cap::{self, Cap};
#[cfg(feature = "caps")]
use crate::credentials::Caps;
use crate::error::Errno;

const _: () = assert!(
    size_of::<Gid>() == size_of::<u32>() && align_of::<Gid>() == align_of::<u32>(),
    "Gid must match u32 layout on Linux"
);

pub(crate) fn groups(groups: &[u32]) -> Result<(), Errno> {
    // SAFETY: `Gid` is `repr(transparent)` over a `RawGid`, which is `u32` on Linux, so the borrowed slice has the same layout as `[Gid]` and stays alive for the call.
    let groups =
        unsafe { core::slice::from_raw_parts(groups.as_ptr().cast::<Gid>(), groups.len()) };

    rustix::thread::set_thread_groups(groups).map_err(Errno::from)
}

pub(crate) fn gid(gid: u32) -> Result<(), Errno> {
    let gid = Gid::from_raw_unchecked(gid);

    rustix::thread::set_thread_res_gid(gid, gid, gid).map_err(Errno::from)
}

pub(crate) fn uid(uid: u32) -> Result<(), Errno> {
    let uid = Uid::from_raw_unchecked(uid);

    rustix::thread::set_thread_res_uid(uid, uid, uid).map_err(Errno::from)
}

pub(crate) fn no_new_privs() -> Result<(), Errno> {
    rustix::thread::set_no_new_privs(true).map_err(Errno::from)
}

#[cfg(feature = "caps")]
pub(crate) fn bounding(kept: Caps) -> Result<(), Errno> {
    for cap in Cap::ALL {
        if kept.contains(cap) {
            continue;
        }
        let capability = CapabilitySet::from_bits_retain(cap::bit(cap));
        rustix::thread::remove_capability_from_bounding_set(capability).map_err(Errno::from)?;
    }

    Ok(())
}

#[cfg(feature = "caps")]
pub(crate) fn effective(kept: Caps) -> Result<(), Errno> {
    let set = CapabilitySet::from_bits_retain(kept.bits());
    rustix::thread::set_capabilities(
        None,
        CapabilitySets {
            effective: set,
            permitted: set,
            inheritable: set,
        },
    )
    .map_err(Errno::from)
}
