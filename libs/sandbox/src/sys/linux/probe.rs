//! Availability probes for the syscalls detection cares about.

use rustix::io::Errno;
use rustix::mount::OpenTreeFlags;
use rustix::process::PidfdFlags;
use rustix::thread::CapabilitySet;

pub(crate) fn pivot_root() -> bool {
    present(&rustix::process::pivot_root("", ""))
}

pub(crate) fn open_tree() -> bool {
    present(&rustix::mount::open_tree(
        rustix::fs::CWD,
        "",
        OpenTreeFlags::empty(),
    ))
}

pub(crate) fn mount_setattr() -> bool {
    let flags: core::ffi::c_long = 0;
    let size: core::ffi::c_long = 0;
    // SAFETY: an empty path with an empty attribute and zero size names no mount, so the kernel rejects the call before touching any state.
    let result = unsafe {
        libc::syscall(
            libc::SYS_mount_setattr,
            core::ffi::c_long::from(libc::AT_FDCWD),
            c"".as_ptr(),
            flags,
            core::ptr::null::<core::ffi::c_void>(),
            size,
        )
    };

    present_raw(result)
}

pub(crate) fn clone3() -> bool {
    let size: core::ffi::c_long = 0;
    // SAFETY: a null argument pointer with zero size passes `access_ok`, and the size check then rejects the call with EINVAL before anything is dereferenced.
    let result = unsafe {
        libc::syscall(
            libc::SYS_clone3,
            core::ptr::null::<core::ffi::c_void>(),
            size,
        )
    };

    present_raw(result)
}

pub(crate) fn pidfd() -> bool {
    present(&rustix::process::pidfd_open(
        rustix::process::getpid(),
        PidfdFlags::empty(),
    ))
}

pub(crate) fn capabilities() -> bool {
    present(&rustix::thread::capabilities(None))
}

pub(crate) fn cap_bounding() -> bool {
    present(&rustix::thread::capability_is_in_bounding_set(
        CapabilitySet::CHOWN,
    ))
}

fn present<T>(result: &rustix::io::Result<T>) -> bool {
    result.as_ref().err() != Some(&Errno::NOSYS)
}

fn present_raw(result: core::ffi::c_long) -> bool {
    if result != -1 {
        return true;
    }

    std::io::Error::last_os_error().raw_os_error() != Some(Errno::NOSYS.raw_os_error())
}
