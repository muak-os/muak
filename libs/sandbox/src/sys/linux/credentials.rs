//! Credential, capability and no-new-privs syscalls.

use core::mem::{align_of, size_of};

use rustix::thread;

#[cfg(feature = "caps")]
use crate::cap::Cap;
#[cfg(feature = "caps")]
use crate::credentials::Caps;
use crate::error::Errno;

const _: () = assert!(
    size_of::<thread::Gid>() == size_of::<u32>() && align_of::<thread::Gid>() == align_of::<u32>(),
    "Gid must match u32 layout on Linux"
);

pub(crate) fn groups(groups: &[u32]) -> Result<(), Errno> {
    // SAFETY: `Gid` is `repr(transparent)` over a `RawGid`, which is `u32` on Linux, so the borrowed slice has the same layout as `[Gid]` and stays alive for the call.
    let groups =
        unsafe { core::slice::from_raw_parts(groups.as_ptr().cast::<thread::Gid>(), groups.len()) };

    thread::set_thread_groups(groups).map_err(Errno::from)
}

pub(crate) fn gid(gid: u32) -> Result<(), Errno> {
    let gid = thread::Gid::from_raw_unchecked(gid);

    thread::set_thread_res_gid(gid, gid, gid).map_err(Errno::from)
}

pub(crate) fn uid(uid: u32) -> Result<(), Errno> {
    let uid = thread::Uid::from_raw_unchecked(uid);

    thread::set_thread_res_uid(uid, uid, uid).map_err(Errno::from)
}

pub(crate) fn no_new_privs() -> Result<(), Errno> {
    thread::set_no_new_privs(true).map_err(Errno::from)
}

#[cfg(feature = "caps")]
pub(crate) fn bounding(kept: Caps) -> Result<(), Errno> {
    for cap in Cap::ALL {
        if kept.contains(cap) {
            continue;
        }
        let capability = thread::CapabilitySet::from_bits_retain(crate::cap::bit(cap));
        thread::remove_capability_from_bounding_set(capability).map_err(Errno::from)?;
    }

    Ok(())
}

#[cfg(feature = "caps")]
pub(crate) fn effective(kept: Caps) -> Result<(), Errno> {
    let set = thread::CapabilitySet::from_bits_retain(kept.bits());
    thread::set_capabilities(
        None,
        thread::CapabilitySets {
            effective: set,
            permitted: set,
            inheritable: set,
        },
    )
    .map_err(Errno::from)
}
