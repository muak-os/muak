//! Integration tests for the post-clone PID environment entry.

#![cfg(feature = "spawn")]

mod common;

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::os::fd::AsFd as _;

    use sandbox::error::{Mechanism, Result, SandboxError};
    use sandbox::policy::Policy;
    use sandbox::probe::Capabilities;
    use sandbox::spawn::cmd::Cmd;
    use sandbox::spawn::environment::PidEnv;
    use sandbox::spawn::process::{self, Child};

    use crate::common;

    fn policy() -> Policy<'static> {
        Policy::new().id(common::identity())
    }

    fn spawn_under(policy: &Policy<'_>, cmd: &Cmd<'_>) -> Result<Child> {
        let resolved = policy.resolve(&Capabilities::empty())?;
        process::run(&resolved, cmd, None)
    }

    #[test]
    fn child_reads_its_own_pid_from_the_environment() {
        // ARRANGE
        let policy = policy();
        let argv = [
            c"/bin/sh",
            c"-c",
            c"printf \"%s %s\" \"$$\" \"$LISTEN_PID\"",
        ];
        let (mut reader, writer) = std::io::pipe().unwrap();
        let mut buffer = [b'X'; 32];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();
        let mut output = String::new();

        // ACT
        let (pid, status) = {
            let cmd = Cmd::new(c"/bin/sh", &argv, &[])
                .stdout(writer.as_fd())
                .pid_env(env)
                .unwrap();
            let child = spawn_under(&policy, &cmd).unwrap();
            let pid = child.pid();
            (pid, child.wait().unwrap())
        };
        drop(writer);
        reader.read_to_string(&mut output).unwrap();

        // ASSERT
        assert_eq!(status.code(), Some(0_i32));
        assert_eq!(output, format!("{pid} {pid}"));
    }

    #[test]
    fn pid_environment_is_exact_nul_terminated_decimal() {
        // ARRANGE
        let policy = policy();
        let argv = [c"/bin/cat", c"/proc/self/environ"];
        let (mut reader, writer) = std::io::pipe().unwrap();
        let mut buffer = [b'X'; 32];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();
        let mut output = Vec::new();

        // ACT
        let (pid, status) = {
            let cmd = Cmd::new(c"/bin/cat", &argv, &[])
                .stdout(writer.as_fd())
                .pid_env(env)
                .unwrap();
            let child = spawn_under(&policy, &cmd).unwrap();
            let pid = child.pid();
            (pid, child.wait().unwrap())
        };
        drop(writer);
        reader.read_to_end(&mut output).unwrap();

        // ASSERT
        assert_eq!(status.code(), Some(0_i32));
        assert_eq!(output, format!("LISTEN_PID={pid}\0").into_bytes());
    }

    #[test]
    fn invalid_environment_names_are_rejected() {
        // ARRANGE
        let names: &[&[u8]] = &[
            b"",
            b"LISTEN=PID",
            b"1LISTEN",
            b"LISTEN\0PID",
            b"LISTEN-PID",
            b"LISTEN PID",
            b"LISTEN\xffPID",
        ];

        // ACT
        let outcomes: Vec<_> = names
            .iter()
            .map(|name| {
                let mut buffer = [b'X'; 64];
                let refused = matches!(
                    PidEnv::new(name, &mut buffer),
                    Err(SandboxError::Unsupported {
                        mechanism: Mechanism::Spawn,
                        ..
                    })
                );
                (*name, refused)
            })
            .collect();

        // ASSERT
        for (name, refused) in outcomes {
            assert!(refused, "invalid name {name:?} was accepted");
        }
    }

    #[test]
    fn a_buffer_too_small_is_rejected() {
        // ARRANGE
        let name = b"LISTEN_PID";
        let mut too_small = [b'X'; 21];
        let mut exact = [b'X'; 22];

        // ACT
        let refused = PidEnv::new(name, &mut too_small);
        let accepted = PidEnv::new(name, &mut exact);

        // ASSERT
        assert!(matches!(
            refused,
            Err(SandboxError::Unsupported {
                mechanism: Mechanism::Spawn,
                ..
            })
        ));
        assert!(accepted.is_ok(), "the exact minimal buffer was rejected");
    }

    #[test]
    fn duplicate_environment_name_is_rejected() {
        // ARRANGE
        let argv = [c"/bin/true"];
        let envp = [c"LISTEN_PID=1"];
        let mut buffer = [b'X'; 32];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();

        // ACT
        let result = Cmd::new(c"/bin/true", &argv, &envp).pid_env(env);

        // ASSERT
        assert!(matches!(
            result,
            Err(SandboxError::Unsupported {
                mechanism: Mechanism::Spawn,
                ..
            })
        ));
    }

    #[test]
    fn non_conflicting_environment_names_are_allowed() {
        // ARRANGE
        let argv = [c"/bin/true"];
        let envp = [c"PATH=/bin", c"LISTEN_PID2=1", c"LISTEN_PID_EXTRA=1"];
        let mut buffer = [b'X'; 32];
        let env = PidEnv::new(b"LISTEN_PID", &mut buffer).unwrap();

        // ACT
        let result = Cmd::new(c"/bin/true", &argv, &envp).pid_env(env);

        // ASSERT
        assert!(result.is_ok(), "similar and unrelated names were refused");
    }
}
