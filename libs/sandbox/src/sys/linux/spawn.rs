//! Process creation, execution, signalling, and reaping syscalls.

use core::ffi::{c_char, c_int};
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd, FromRawFd as _, OwnedFd};

use rustix::io::{Errno as SysErrno, FdFlags};
use rustix::process::{Pid, Signal, WaitOptions, WaitStatus};

use crate::error::Errno;

const MAX_SIGNAL: c_int = 64;

// Asks the kernel to create a pidfd for the new child and store its number through the `pidfd` pointer field.
const CLONE_PIDFD: u64 = 0x0000_1000;

// Creates the child inside the cgroup the `cgroup` field names, instead of placing it there once it runs.
const CLONE_INTO_CGROUP: u64 = 0x0000_0002_0000_0000;

/// Outcome of a `clone3` call, told apart by whether the caller is the parent.
#[derive(Debug)]
pub(crate) enum Cloned {
    /// The caller is the new child, which continues from the call.
    Child,
    /// The caller is the parent, which now owns the child and its pidfd.
    Parent {
        /// Process identifier of the new child.
        pid: Pid,
        /// Descriptor that names the new child, always present.
        pidfd: OwnedFd,
    },
}

pub(crate) fn pipe() -> Result<(OwnedFd, OwnedFd), Errno> {
    rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).map_err(Errno::from)
}

pub(crate) fn at_least(fd: OwnedFd, floor: c_int) -> Result<OwnedFd, Errno> {
    if fd.as_raw_fd() >= floor {
        return Ok(fd);
    }
    rustix::io::fcntl_dupfd_cloexec(fd.as_fd(), floor).map_err(Errno::from)
}

pub(crate) fn duplicate_above(fd: BorrowedFd<'_>, floor: c_int) -> Result<OwnedFd, Errno> {
    rustix::io::fcntl_dupfd_cloexec(fd, floor).map_err(Errno::from)
}

pub(crate) fn clone3(cgroup: Option<BorrowedFd<'_>>) -> Result<Cloned, Errno> {
    let mut pidfd_number: c_int = -1;
    // SAFETY: every field of `clone_args` is a plain integer, so an all-zero value is valid.
    let mut args: libc::clone_args = unsafe { core::mem::zeroed() };
    args.exit_signal = u64::from(Signal::CHILD.as_raw().unsigned_abs());
    args.flags = CLONE_PIDFD;
    args.pidfd = u64::try_from((&raw mut pidfd_number).addr())
        .map_err(|_error| Errno::from(SysErrno::INVAL))?;
    if let Some(directory) = cgroup {
        args.flags |= CLONE_INTO_CGROUP;
        args.cgroup = u64::from(directory.as_raw_fd().unsigned_abs());
    }
    // SAFETY: `args` and `pidfd_number` are initialized stack values that outlive the call and the kernel reads exactly the size given; without `CLONE_VM` the child continues in a copy of this address space where only allocation free and lock free code runs.
    let result = unsafe {
        libc::syscall(
            libc::SYS_clone3,
            &raw const args,
            size_of::<libc::clone_args>(),
        )
    };
    if result == -1 {
        return Err(last());
    }
    if result == 0 {
        return Ok(Cloned::Child);
    }
    let raw_pid = c_int::try_from(result).map_err(|_error| Errno::from(SysErrno::INVAL))?;
    if pidfd_number < 0_i32 {
        return Err(Errno::from(SysErrno::INVAL));
    }
    let pid = Pid::from_raw(raw_pid).ok_or(Errno::from(SysErrno::INVAL))?;

    // SAFETY: the kernel stored a freshly created descriptor number that no other value owns.
    let pidfd = unsafe { OwnedFd::from_raw_fd(pidfd_number) };
    Ok(Cloned::Parent { pid, pidfd })
}

/// # Safety
///
/// `program` must point to a NUL terminated string, and `argv` and `envp` to null terminated arrays of NUL terminated strings that stay valid for the call.
pub(crate) unsafe fn exec(
    program: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> Errno {
    // SAFETY: the caller guarantees every pointer is valid, NUL terminated and alive, which is exactly what execve reads.
    unsafe {
        libc::execve(program, argv, envp);
    }

    last()
}

pub(crate) fn redirect(source: c_int, target: c_int) -> Result<(), Errno> {
    // SAFETY: dup2 reads only the two scalar descriptor numbers, so no pointer is involved.
    let result = unsafe { libc::dup2(source, target) };

    check(result)
}

pub(crate) fn clear_cloexec(fd: c_int) -> Result<(), Errno> {
    // SAFETY: the descriptor is open in the child and stays open across both calls, so borrowing it for their duration is valid.
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let flags = rustix::io::fcntl_getfd(fd).map_err(Errno::from)?;

    rustix::io::fcntl_setfd(fd, flags & !FdFlags::CLOEXEC).map_err(Errno::from)
}

pub(crate) fn reset_signals() -> Result<(), Errno> {
    block_all()?;
    // SAFETY: an all-zero `sigaction` is a valid value, so no initialized field is lost.
    let mut action: libc::sigaction = unsafe { core::mem::zeroed() };
    action.sa_sigaction = libc::SIG_DFL;
    // SAFETY: `action.sa_mask` is a plain byte array inside the zeroed struct, and `sigemptyset` writes only to that initialized field.
    unsafe {
        libc::sigemptyset(&raw mut action.sa_mask);
    }
    for signal in 1_i32..=MAX_SIGNAL {
        // SAFETY: `action` is fully initialized and outlives the call, and the kernel only reads it; `SIGKILL` and `SIGSTOP` reject the change, so their error is deliberately ignored.
        unsafe {
            libc::sigaction(signal, &raw const action, core::ptr::null_mut());
        }
    }

    Ok(())
}

pub(crate) fn restore_signals() -> Result<(), Errno> {
    // SAFETY: an all-zero `sigset_t` is a valid empty set.
    let mut set: libc::sigset_t = unsafe { core::mem::zeroed() };
    // SAFETY: `set` is a plain byte array inside the zeroed struct, and `sigemptyset` writes only to that initialized value.
    unsafe {
        libc::sigemptyset(&raw mut set);
    }
    // SAFETY: `set` is initialized and outlives the call; a null old set asks the kernel not to write anything back.
    let result =
        unsafe { libc::sigprocmask(libc::SIG_SETMASK, &raw const set, core::ptr::null_mut()) };

    check(result)
}

pub(crate) fn wait(pid: Pid) -> Result<WaitStatus, Errno> {
    loop {
        let outcome = rustix::process::waitpid(Some(pid), WaitOptions::empty());
        let error = match outcome {
            Ok(Some((_, status))) => return Ok(status),
            Ok(None) => return Err(Errno::from(SysErrno::CHILD)),
            Err(error) => error,
        };
        if error != SysErrno::INTR {
            return Err(Errno::from(error));
        }
    }
}

pub(crate) fn kill(pid: Pid, signal: Signal) -> Result<(), Errno> {
    rustix::process::kill_process(pid, signal).map_err(Errno::from)
}

pub(crate) fn reap(pid: Pid) {
    loop {
        let Err(error) = rustix::process::waitpid(Some(pid), WaitOptions::empty()) else {
            return;
        };
        if error != SysErrno::INTR {
            return;
        }
    }
}

fn block_all() -> Result<(), Errno> {
    // SAFETY: an all-zero `sigset_t` is a valid empty set.
    let mut set: libc::sigset_t = unsafe { core::mem::zeroed() };
    // SAFETY: `set` is a plain byte array inside the zeroed struct, and `sigfillset` writes only to that initialized value.
    unsafe {
        libc::sigfillset(&raw mut set);
    }
    // SAFETY: `set` is initialized and outlives the call; a null old set asks the kernel not to write anything back.
    let result =
        unsafe { libc::sigprocmask(libc::SIG_SETMASK, &raw const set, core::ptr::null_mut()) };

    check(result)
}

fn check(result: c_int) -> Result<(), Errno> {
    if result == -1_i32 {
        Err(last())
    } else {
        Ok(())
    }
}

fn last() -> Errno {
    let raw = std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(SysErrno::IO.raw_os_error());

    Errno::new(raw)
}
