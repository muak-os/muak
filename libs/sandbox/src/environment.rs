//! Caller-owned environment entries filled with the child process identifier.

use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char};

use rustix::io::Errno as SysErrno;

use crate::error::{Errno, Mechanism, Result, SandboxError};

const MAX_PID_DIGITS: usize = 10;
const ASSIGNMENT: u8 = b'=';

/// Caller-owned environment buffer that receives the child PID after `clone3`.
///
/// [`PidEnv::new`] writes `NAME=` into the buffer immediately. The forked child then writes its decimal process identifier and a NUL terminator into its inherited copy of the buffer before `execve`; the caller's buffer never receives the digits.
#[derive(Debug)]
pub struct PidEnv<'a> {
    buffer: &'a UnsafeCell<[u8]>,
    value_start: usize,
}

// SAFETY: `PidEnv` exclusively owns the caller's buffer for its lifetime, and its `&UnsafeCell` field makes it `!Sync`, so moving it to another thread transfers unique ownership without aliasing.
unsafe impl Send for PidEnv<'_> {}

impl<'a> PidEnv<'a> {
    /// Returns a PID environment entry named `name` stored in `buffer`.
    ///
    /// Writes `NAME=` into `buffer` immediately. The forked child later writes its decimal process identifier and a NUL terminator into its inherited copy of the buffer before `execve`, so the caller's buffer never receives the digits.
    ///
    /// `name` must be a non-empty ASCII identifier starting with a letter or underscore and continuing with letters, digits or underscores. `buffer` must be large enough for `name`, `=`, the decimal digits of the largest process identifier and a NUL terminator.
    ///
    /// # Errors
    ///
    /// Returns [`SandboxError::Unsupported`] when the name is invalid or the buffer is too small.
    pub fn new(name: &[u8], buffer: &'a mut [u8]) -> Result<Self> {
        if !valid_name(name) {
            return Err(unsupported(
                "use an environment variable name made of ASCII letters, digits and underscores, not starting with a digit",
            ));
        }
        let Some(prefix) = name.len().checked_add(1) else {
            return Err(too_small());
        };
        let Some(required) = prefix
            .checked_add(MAX_PID_DIGITS)
            .and_then(|length| length.checked_add(1))
        else {
            return Err(too_small());
        };
        if buffer.len() < required {
            return Err(too_small());
        }
        let Some(head) = buffer.get_mut(..name.len()) else {
            return Err(too_small());
        };
        head.copy_from_slice(name);
        let Some(separator) = buffer.get_mut(name.len()) else {
            return Err(too_small());
        };
        *separator = ASSIGNMENT;

        Ok(Self {
            buffer: UnsafeCell::from_mut(buffer),
            value_start: prefix,
        })
    }

    pub(crate) const fn as_ptr(&self) -> *const c_char {
        self.buffer.get().cast::<u8>().cast::<c_char>()
    }

    pub(crate) fn write_pid(&self, pid: i32) -> core::result::Result<(), Errno> {
        if pid <= 0_i32 {
            return Err(invalid());
        }
        let mut digits = [0_u8; MAX_PID_DIGITS];
        let length = decimal(pid, &mut digits)?;
        let bytes = digits.get(..length).ok_or_else(invalid)?;
        let end = self.value_start.checked_add(length).ok_or_else(invalid)?;
        // SAFETY: `PidEnv::new` gives this value unique ownership of the caller's buffer for `'a`, and `write_pid` runs in the forked single-threaded child before `execve`, where no other reference to the buffer exists.
        let buffer = unsafe { &mut *self.buffer.get() };
        if end >= buffer.len() {
            return Err(invalid());
        }
        let Some(value) = buffer.get_mut(self.value_start..end) else {
            return Err(invalid());
        };
        value.copy_from_slice(bytes);
        let Some(terminator) = buffer.get_mut(end) else {
            return Err(invalid());
        };
        *terminator = 0;

        Ok(())
    }

    fn conflicts(&self, envp: &[&CStr]) -> bool {
        let Some(name_len) = self.value_start.checked_sub(1) else {
            return false;
        };
        // SAFETY: `PidEnv` uniquely owns the buffer, and conflicts runs before any child writes the PID, so a shared read finds no live mutable access.
        let buffer = unsafe { &*self.buffer.get() };
        let Some(name) = buffer.get(..name_len) else {
            return false;
        };
        envp.iter().any(|entry| named(entry, name))
    }
}

pub(crate) fn checked<'a>(env: PidEnv<'a>, envp: &[&CStr]) -> Result<PidEnv<'a>> {
    if env.conflicts(envp) {
        return Err(duplicate());
    }

    Ok(env)
}

const fn duplicate() -> SandboxError {
    unsupported("choose a variable name that the environment does not already define")
}

fn valid_name(name: &[u8]) -> bool {
    let Some((first, rest)) = name.split_first() else {
        return false;
    };

    (*first == b'_' || first.is_ascii_alphabetic())
        && rest
            .iter()
            .all(|byte| *byte == b'_' || byte.is_ascii_alphanumeric())
}

fn decimal(pid: i32, digits: &mut [u8; MAX_PID_DIGITS]) -> core::result::Result<usize, Errno> {
    let mut remaining = pid.unsigned_abs();
    let mut length = 0_usize;
    while remaining > 0_u32 {
        let digit = remaining.checked_rem(10).ok_or_else(invalid)?;
        let digit = u8::try_from(digit).map_err(|_error| invalid())?;
        let slot = digits.get_mut(length).ok_or_else(invalid)?;
        *slot = b'0'.saturating_add(digit);
        length = length.checked_add(1).ok_or_else(invalid)?;
        remaining = remaining.checked_div(10).ok_or_else(invalid)?;
    }
    digits.get_mut(..length).ok_or_else(invalid)?.reverse();

    Ok(length)
}

fn named(entry: &CStr, name: &[u8]) -> bool {
    let Some(rest) = entry.to_bytes().strip_prefix(name) else {
        return false;
    };

    rest.first().is_none_or(|byte| *byte == ASSIGNMENT)
}

const fn unsupported(detail: &'static str) -> SandboxError {
    SandboxError::Unsupported {
        mechanism: Mechanism::Spawn,
        detail,
    }
}

const fn too_small() -> SandboxError {
    unsupported("the buffer cannot hold NAME=, a decimal PID and a NUL terminator")
}

fn invalid() -> Errno {
    Errno::from(SysErrno::INVAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_pid_writes_single_digit_with_nul_and_keeps_trailing_bytes() {
        // ARRANGE
        let mut buffer = [b'X'; 32];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();

        // ACT
        env.write_pid(7_i32).unwrap();

        // ASSERT
        assert_eq!(&buffer[..13], b"LISTEN_PID=7\0");
        assert!(buffer[13..].iter().all(|byte| *byte == b'X'));
    }

    #[test]
    fn write_pid_writes_maximum_pid_and_keeps_trailing_bytes() {
        // ARRANGE
        let mut buffer = [b'X'; 32];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();

        // ACT
        env.write_pid(i32::MAX).unwrap();

        // ASSERT
        assert_eq!(&buffer[..22], b"LISTEN_PID=2147483647\0");
        assert!(buffer[22..].iter().all(|byte| *byte == b'X'));
    }

    #[test]
    fn write_pid_fits_the_exact_minimal_buffer() {
        // ARRANGE
        let mut buffer = [b'X'; 22];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();

        // ACT
        env.write_pid(i32::MAX).unwrap();

        // ASSERT
        assert_eq!(&buffer, b"LISTEN_PID=2147483647\0");
    }

    #[test]
    fn write_pid_rejects_non_positive_pid_and_keeps_buffer() {
        // ARRANGE
        let pids = [0_i32, -1_i32, i32::MIN];
        let mut buffers = [[b'X'; 32]; 3];

        // ACT
        let outcomes: Vec<_> = pids
            .iter()
            .zip(buffers.iter_mut())
            .map(|(pid, buffer)| {
                let env = PidEnv::new(b"LISTEN_PID", buffer).unwrap();
                env.write_pid(*pid)
            })
            .collect();

        // ASSERT
        for (pid, outcome) in pids.iter().zip(outcomes) {
            assert_eq!(outcome, Err(invalid()), "pid {pid} was not rejected");
        }
        for buffer in &buffers {
            assert_eq!(&buffer[..11], b"LISTEN_PID=");
            assert!(buffer[11..].iter().all(|byte| *byte == b'X'));
        }
    }

    #[test]
    fn conflicts_matches_only_the_exact_name() {
        // ARRANGE
        let mut buffer = [b'X'; 32];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();
        let assignment = [c"LISTEN_PID=1"];
        let bare = [c"LISTEN_PID"];
        let digit_suffix = [c"LISTEN_PID2=1"];
        let underscore_suffix = [c"LISTEN_PID_EXTRA=1"];
        let empty: [&CStr; 0] = [];
        let other = [c"PATH=/bin", c"LISTEN_PID2=1"];

        // ACT
        let assignment_conflict = env.conflicts(&assignment);
        let bare_conflict = env.conflicts(&bare);
        let digit_conflict = env.conflicts(&digit_suffix);
        let underscore_conflict = env.conflicts(&underscore_suffix);
        let empty_conflict = env.conflicts(&empty);
        let other_conflict = env.conflicts(&other);

        // ASSERT
        assert!(assignment_conflict, "LISTEN_PID=1 must conflict");
        assert!(bare_conflict, "LISTEN_PID must conflict");
        assert!(!digit_conflict, "LISTEN_PID2=1 must not conflict");
        assert!(!underscore_conflict, "LISTEN_PID_EXTRA=1 must not conflict");
        assert!(!empty_conflict, "an empty environment must not conflict");
        assert!(!other_conflict, "unrelated entries must not conflict");
    }
}
