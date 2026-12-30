//! Integration tests for spawning under a policy.

#![cfg(feature = "spawn")]

extern crate alloc;

mod common;

#[cfg(test)]
mod tests {
    use alloc::ffi::CString;
    use core::ffi::c_int;
    use std::io::Read as _;
    use std::os::fd::{AsFd as _, AsRawFd as _};
    use std::os::unix::process::ExitStatusExt as _;

    use sandbox::error::{Mechanism, Result, SandboxError};
    use sandbox::policy::Policy;
    use sandbox::probe::Capabilities;
    use sandbox::spawn::cmd::Cmd;
    use sandbox::spawn::process::{self, Child, Signal};

    use crate::common;

    const ENOENT: i32 = 2;
    const EBADF: i32 = 9;

    fn spawn_under(policy: &Policy<'_>, cmd: &Cmd<'_>) -> Result<Child> {
        let resolved = policy.resolve(&Capabilities::empty())?;
        process::run(&resolved, cmd, None)
    }

    fn identity() -> Policy<'static> {
        Policy::new().id(common::identity())
    }

    #[test]
    fn successful_run_reports_the_exit_status() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/bin/sh", c"-c", c"exit 7"];
        let cmd = Cmd::new(c"/bin/sh", &argv, &[]);

        // ACT
        let child = spawn_under(&policy, &cmd).unwrap();
        let status = child.wait().unwrap();

        // ASSERT
        assert_eq!(status.code(), Some(7_i32));
    }

    #[test]
    fn missing_program_is_denied_at_exec() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/nonexistent/sandbox/program"];
        let cmd = Cmd::new(c"/nonexistent/sandbox/program", &argv, &[]);

        // ACT
        let result = spawn_under(&policy, &cmd);

        // ASSERT
        match result {
            Err(SandboxError::Denied {
                mechanism: Mechanism::Spawn,
                source,
            }) => assert_eq!(source.raw(), ENOENT),
            other => panic!("expected a denied exec, got {other:?}"),
        }
    }

    #[test]
    fn stdout_is_captured_through_a_pipe() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/bin/sh", c"-c", c"printf captured"];
        let (mut reader, writer) = std::io::pipe().unwrap();
        let mut output = String::new();

        // ACT
        let status = {
            let cmd = Cmd::new(c"/bin/sh", &argv, &[]).stdout(writer.as_fd());
            let child = spawn_under(&policy, &cmd).unwrap();
            child.wait().unwrap()
        };
        drop(writer);
        reader.read_to_string(&mut output).unwrap();

        // ASSERT
        assert_eq!(status.code(), Some(0_i32));
        assert_eq!(output, "captured");
    }

    #[test]
    fn passed_descriptor_reaches_the_child() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/bin/sh", c"-c", c"printf passed >&3"];
        let (mut reader, writer) = std::io::pipe().unwrap();
        let pass = [(writer.as_fd(), 3_i32)];
        let mut output = String::new();

        // ACT
        let status = {
            let cmd = Cmd::new(c"/bin/sh", &argv, &[]).pass(&pass);
            let child = spawn_under(&policy, &cmd).unwrap();
            child.wait().unwrap()
        };
        drop(writer);
        reader.read_to_string(&mut output).unwrap();

        // ASSERT
        assert_eq!(status.code(), Some(0_i32));
        assert_eq!(output, "passed");
    }

    #[test]
    fn swapped_passed_descriptors_keep_their_own_sources() {
        // ARRANGE
        let policy = identity();
        let (mut first_reader, first_writer) = std::io::pipe().unwrap();
        let (mut second_reader, second_writer) = std::io::pipe().unwrap();
        let first = first_writer.as_raw_fd();
        let second = second_writer.as_raw_fd();
        let pass = [
            (first_writer.as_fd(), second),
            (second_writer.as_fd(), first),
        ];
        let script =
            CString::new(format!("printf first >&{second}; printf second >&{first}")).unwrap();
        let argv = [c"/bin/sh", c"-c", script.as_c_str()];
        let mut first_output = String::new();
        let mut second_output = String::new();

        // ACT
        let status = {
            let cmd = Cmd::new(c"/bin/sh", &argv, &[]).pass(&pass);
            let child = spawn_under(&policy, &cmd).unwrap();
            child.wait().unwrap()
        };
        drop(first_writer);
        drop(second_writer);
        first_reader.read_to_string(&mut first_output).unwrap();
        second_reader.read_to_string(&mut second_output).unwrap();

        // ASSERT
        assert_eq!(status.code(), Some(0_i32));
        assert_eq!(first_output, "first");
        assert_eq!(second_output, "second");
    }

    #[test]
    fn failing_pass_is_denied_at_exec() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/bin/true"];
        let (_reader, writer) = std::io::pipe().unwrap();
        let pass = [(writer.as_fd(), -1_i32)];
        let cmd = Cmd::new(c"/bin/true", &argv, &[]).pass(&pass);

        // ACT
        let result = spawn_under(&policy, &cmd);

        // ASSERT
        match result {
            Err(SandboxError::Denied {
                mechanism: Mechanism::Spawn,
                source,
            }) => assert_eq!(source.raw(), EBADF),
            other => panic!("expected a denied exec, got {other:?}"),
        }
    }

    #[test]
    fn the_child_pidfd_names_the_child() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/bin/sh", c"-c", c"sleep 30"];
        let cmd = Cmd::new(c"/bin/sh", &argv, &[]);
        // The pidfd comes from `clone3`, so it does not depend on a probed capability.
        let resolved = policy.resolve(&Capabilities::empty()).unwrap();
        let child = process::run(&resolved, &cmd, None).unwrap();

        // ACT
        let flags = rustix::io::fcntl_getfd(child.pidfd());
        let sent = rustix::process::pidfd_send_signal(child.pidfd(), Signal::TERM);
        let status = child.wait().unwrap();

        // ASSERT
        assert!(
            flags.is_ok(),
            "the child pidfd is not a live descriptor: {flags:?}"
        );
        assert!(
            sent.is_ok(),
            "the pidfd could not signal the child: {sent:?}"
        );
        assert_eq!(
            status.signal(),
            Some(Signal::TERM.as_raw()),
            "the signal went somewhere other than the child"
        );
    }

    #[test]
    fn killing_a_child_is_reported_as_a_signal() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/bin/sh", c"-c", c"sleep 30"];
        let cmd = Cmd::new(c"/bin/sh", &argv, &[]);
        let child = spawn_under(&policy, &cmd).unwrap();

        // ACT
        child.signal(Signal::KILL).unwrap();
        let status = child.wait().unwrap();

        // ASSERT
        assert_eq!(status.signal(), Some(Signal::KILL.as_raw()));
    }

    #[test]
    fn wait_survives_a_signal_storm() {
        // ARRANGE
        let policy = identity();
        let argv = [c"/bin/sh", c"-c", c"cat"];
        let (reader, writer) = std::io::pipe().unwrap();
        let cmd = Cmd::new(c"/bin/sh", &argv, &[]).stdin(reader.as_fd());
        let child = spawn_under(&policy, &cmd).unwrap();
        drop(reader);
        install_handler();

        // ACT
        let status = std::thread::scope(|scope| {
            let storm = scope.spawn(storm);
            let waiter = scope.spawn(move || child.wait());
            storm.join().unwrap();
            drop(writer);
            waiter.join().unwrap()
        });

        // ASSERT
        assert_eq!(status.unwrap().code(), Some(0_i32));
    }

    #[test]
    fn eight_threads_spawn_twenty_children_each() {
        // ARRANGE
        let threads: Vec<_> = core::iter::repeat_with(|| std::thread::spawn(spawn_twenty))
            .take(8)
            .collect();

        // ACT
        let outcomes: Vec<_> = threads
            .into_iter()
            .map(std::thread::JoinHandle::join)
            .collect();

        // ASSERT
        for outcome in outcomes {
            assert!(outcome.is_ok(), "a spawning thread panicked");
        }
    }

    extern "C" fn quiet(_signal: c_int) {}

    fn storm() {
        for _ in 0_i32..5_000_i32 {
            let pid = rustix::process::getpid();
            rustix::process::kill_process(pid, Signal::USR1).unwrap();
        }
    }

    fn spawn_twenty() {
        for _ in 0_i32..20_i32 {
            let policy = identity();
            let argv = [c"/bin/sh", c"-c", c"exit 0"];
            let cmd = Cmd::new(c"/bin/sh", &argv, &[]);
            let child = spawn_under(&policy, &cmd).unwrap();
            assert_eq!(child.wait().unwrap().code(), Some(0_i32));
        }
    }

    fn install_handler() {
        // SAFETY: an all-zero `sigaction` is a valid value.
        let mut action: libc::sigaction = unsafe { core::mem::zeroed() };
        let handler: *const () = core::ptr::from_ref(&quiet).cast();
        action.sa_sigaction = handler.addr();
        // SAFETY: the mask is an initialized field of the zeroed struct, and `sigemptyset` writes only to it.
        unsafe {
            libc::sigemptyset(&raw mut action.sa_mask);
        }
        // SAFETY: `action` is initialized and outlives the call; a null old action asks the kernel to skip the previous handler.
        let result = unsafe {
            libc::sigaction(
                Signal::USR1.as_raw(),
                &raw const action,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(result, 0_i32);
    }
}
