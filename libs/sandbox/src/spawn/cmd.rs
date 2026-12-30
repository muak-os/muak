//! Building a command to execute under a resolved policy.

use core::ffi::CStr;
use std::os::fd::{BorrowedFd, RawFd};

use crate::error::Result;
use crate::spawn::environment::{self, PidEnv};

/// A command to execute, built from NUL terminated byte strings.
#[derive(Debug)]
pub struct Cmd<'a> {
    pub(super) program: &'a CStr,
    pub(super) argv: &'a [&'a CStr],
    pub(super) envp: &'a [&'a CStr],
    pub(super) pid_env: Option<PidEnv<'a>>,
    pub(super) stdin: Option<BorrowedFd<'a>>,
    pub(super) stdout: Option<BorrowedFd<'a>>,
    pub(super) stderr: Option<BorrowedFd<'a>>,
    pub(super) pass: &'a [(BorrowedFd<'a>, RawFd)],
}

impl<'a> Cmd<'a> {
    /// Returns a command running `program` with `argv` and `envp`.
    #[must_use = "the command is the value the caller asked for"]
    pub const fn new(program: &'a CStr, argv: &'a [&'a CStr], envp: &'a [&'a CStr]) -> Self {
        Self {
            program,
            argv,
            envp,
            pid_env: None,
            stdin: None,
            stdout: None,
            stderr: None,
            pass: &[],
        }
    }

    /// Returns this command with `fd` installed as standard input.
    #[must_use = "the command is the value the caller asked for"]
    pub const fn stdin(mut self, fd: BorrowedFd<'a>) -> Self {
        self.stdin = Some(fd);
        self
    }

    /// Returns this command with `fd` installed as standard output.
    #[must_use = "the command is the value the caller asked for"]
    pub const fn stdout(mut self, fd: BorrowedFd<'a>) -> Self {
        self.stdout = Some(fd);
        self
    }

    /// Returns this command with `fd` installed as standard error.
    #[must_use = "the command is the value the caller asked for"]
    pub const fn stderr(mut self, fd: BorrowedFd<'a>) -> Self {
        self.stderr = Some(fd);
        self
    }

    /// Returns this command with every `(fd, target)` pair duplicated onto `target` in the child before exec.
    #[must_use = "the command is the value the caller asked for"]
    pub const fn pass(mut self, pass: &'a [(BorrowedFd<'a>, RawFd)]) -> Self {
        self.pass = pass;
        self
    }

    /// Returns this command with `env` added to the child environment.
    ///
    /// # Errors
    ///
    /// Returns [`SandboxError::Unsupported`](crate::error::SandboxError::Unsupported) when the command environment already defines the variable named by `env`.
    pub fn pid_env(mut self, env: PidEnv<'a>) -> Result<Self> {
        self.pid_env = Some(environment::checked(env, self.envp)?);

        Ok(self)
    }
}
