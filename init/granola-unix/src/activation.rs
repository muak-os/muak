//! Builds socket activation descriptors and environment for spawned services.

use alloc::ffi::CString;
use std::ffi::{OsStr, OsString};
use std::os::fd::{AsFd as _, BorrowedFd, RawFd};
use std::os::unix::ffi::OsStringExt as _;

use anyhow::{Context as _, Result};
use sandbox::environment::PidEnv;

use crate::socket::BoundSocket;

const FIRST_LISTEN_FD: RawFd = 3;
const RESERVED_NAMES: [&str; 3] = ["LISTEN_PID", "LISTEN_FDS", "LISTEN_FDNAMES"];

/// Caller-owned buffer size sufficient for `LISTEN_PID`, a decimal PID and a NUL.
pub(crate) const PID_BUFFER_LEN: usize = 32;

/// Environment entries and PID placeholder prepared for one child.
pub(crate) struct Activation<'a> {
    pub(crate) env: Vec<CString>,
    pub(crate) pid_env: Option<PidEnv<'a>>,
}

/// Builds the activation environment from granola's own environment.
pub(crate) fn build<'a>(
    sockets: &[BoundSocket],
    pid_buffer: &'a mut [u8],
) -> Result<Activation<'a>> {
    build_from(std::env::vars_os(), sockets, pid_buffer)
}

/// Builds the activation environment from `vars` and the service sockets.
pub(crate) fn build_from<'a>(
    vars: impl Iterator<Item = (OsString, OsString)>,
    sockets: &[BoundSocket],
    pid_buffer: &'a mut [u8],
) -> Result<Activation<'a>> {
    let mut env = environment_from(vars)?;
    let pid_env = if sockets.is_empty() {
        None
    } else {
        push_var(&mut env, "LISTEN_FDS", &sockets.len().to_string())?;
        push_var(&mut env, "LISTEN_FDNAMES", &fd_names(sockets))?;
        Some(
            PidEnv::new(b"LISTEN_PID", pid_buffer)
                .context("Failed to prepare the LISTEN_PID environment")?,
        )
    };

    Ok(Activation { env, pid_env })
}

/// Maps service sockets to contiguous descriptors starting at three.
pub(crate) fn pass(sockets: &[BoundSocket]) -> Result<Vec<(BorrowedFd<'_>, RawFd)>> {
    let mut pass = Vec::with_capacity(sockets.len());
    for (index, socket) in sockets.iter().enumerate() {
        let offset = RawFd::try_from(index).context("Too many socket activation descriptors")?;
        let target = FIRST_LISTEN_FD
            .checked_add(offset)
            .context("Too many socket activation descriptors")?;
        pass.push((socket.fd.as_fd(), target));
    }

    Ok(pass)
}

fn environment_from(vars: impl Iterator<Item = (OsString, OsString)>) -> Result<Vec<CString>> {
    let mut entries = Vec::new();
    for (key, value) in vars {
        if RESERVED_NAMES
            .iter()
            .any(|reserved| key == OsStr::new(reserved))
        {
            continue;
        }
        let mut entry = key;
        entry.push(OsStr::new("="));
        entry.push(&value);
        entries.push(
            CString::new(entry.into_vec()).context("an environment entry contains a NUL byte")?,
        );
    }

    Ok(entries)
}

fn push_var(env: &mut Vec<CString>, key: &str, value: &str) -> Result<()> {
    let entry = CString::new(format!("{key}={value}"))
        .with_context(|| format!("Invalid value for {key}"))?;
    env.push(entry);

    Ok(())
}

fn fd_names(sockets: &[BoundSocket]) -> String {
    let mut names = String::new();
    for (index, socket) in sockets.iter().enumerate() {
        if index > 0 {
            names.push(':');
        }
        names.push_str(&socket.name);
    }

    names
}

#[cfg(test)]
mod tests {
    use core::ffi::CStr;
    use std::io::Read as _;
    use std::os::fd::{AsRawFd as _, OwnedFd};
    use std::path::Path;
    use std::process::ExitStatus;

    use sandbox::credentials::Id;
    use sandbox::policy::Policy;
    use sandbox::probe::Capabilities;
    use sandbox::spawn::{self, Cmd};

    use super::*;
    use crate::socket::{self, BoundSocket};
    use crate::socket_spec::SocketDeclaration;

    fn bound(name: &str) -> BoundSocket {
        let file = std::fs::File::open("/dev/null").expect("open /dev/null");
        BoundSocket {
            name: name.to_owned(),
            path: Path::new("/dev/null").to_path_buf(),
            fd: OwnedFd::from(file),
        }
    }

    fn declaration(path: &Path) -> SocketDeclaration {
        SocketDeclaration {
            name: "api".to_owned(),
            path: path.to_path_buf(),
            mode: None,
            directory_mode: None,
        }
    }

    fn render(env: &[CString]) -> Vec<String> {
        env.iter()
            .map(|entry| entry.to_string_lossy().into_owned())
            .collect()
    }

    fn vars(entries: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        entries
            .iter()
            .map(|&(key, value)| (OsString::from(key), OsString::from(value)))
            .collect()
    }

    fn current_policy() -> Policy<'static> {
        let uid = rustix::process::geteuid().as_raw();
        let gid = rustix::process::getegid().as_raw();

        Policy::new().id(Id::new(uid, gid))
    }

    fn run_shell(
        sockets: &[BoundSocket],
        vars: impl Iterator<Item = (OsString, OsString)>,
        script: &str,
    ) -> (String, i32, ExitStatus) {
        let mut pid_buffer = [0_u8; PID_BUFFER_LEN];
        let Activation { env, pid_env } =
            build_from(vars, sockets, &mut pid_buffer).expect("activation");
        let script = CString::new(script).expect("script");
        let argv = [c"/bin/sh", c"-c", script.as_c_str()];
        let envp: Vec<&CStr> = env.iter().map(CString::as_c_str).collect();
        let passed = pass(sockets).expect("pass");
        let (mut reader, writer) = std::io::pipe().expect("pipe");
        let policy = current_policy();
        let resolved = policy
            .resolve(&Capabilities::empty())
            .expect("resolved policy");
        let mut output = String::new();

        let (pid, status) = {
            let cmd = Cmd::new(c"/bin/sh", &argv, &envp)
                .stdout(writer.as_fd())
                .pass(&passed);
            let cmd = match pid_env {
                Some(pid_env) => cmd.pid_env(pid_env).expect("pid env"),
                None => cmd,
            };
            let child = spawn::run(&resolved, &cmd, None).expect("spawn");
            let pid = child.pid().as_raw_nonzero().get();
            (pid, child.wait().expect("wait"))
        };
        drop(writer);
        reader.read_to_string(&mut output).expect("read output");

        (output, pid, status)
    }

    #[test]
    fn environment_entries_use_equals_separators() {
        // ARRANGE
        let vars = vars(&[("KEY", "value")]);

        // ACT
        let entries = environment_from(vars.into_iter()).expect("environment");

        // ASSERT
        assert_eq!(render(&entries), ["KEY=value"]);
    }

    #[test]
    fn activation_strips_inherited_listen_variables_without_sockets() {
        // ARRANGE
        let vars = vars(&[
            ("PATH", "/bin"),
            ("LISTEN_PID", "123"),
            ("LISTEN_FDS", "2"),
            ("LISTEN_FDNAMES", "api:admin"),
        ]);
        let mut buffer = [0_u8; PID_BUFFER_LEN];

        // ACT
        let activation = build_from(vars.into_iter(), &[], &mut buffer).expect("activation");

        // ASSERT
        assert_eq!(render(&activation.env), ["PATH=/bin"]);
        assert!(activation.pid_env.is_none());
    }

    #[test]
    fn one_socket_sets_fds_names_and_pid() {
        // ARRANGE
        let sockets = [bound("api")];
        let mut buffer = [0_u8; PID_BUFFER_LEN];

        // ACT
        let activation =
            build_from(core::iter::empty(), &sockets, &mut buffer).expect("activation");

        // ASSERT
        assert_eq!(
            render(&activation.env),
            ["LISTEN_FDS=1", "LISTEN_FDNAMES=api"]
        );
        assert!(activation.pid_env.is_some());
    }

    #[test]
    fn two_sockets_keep_declaration_order_in_fd_names() {
        // ARRANGE
        let sockets = [bound("api"), bound("admin")];
        let mut buffer = [0_u8; PID_BUFFER_LEN];

        // ACT
        let activation =
            build_from(core::iter::empty(), &sockets, &mut buffer).expect("activation");

        // ASSERT
        assert_eq!(
            render(&activation.env),
            ["LISTEN_FDS=2", "LISTEN_FDNAMES=api:admin"]
        );
        assert!(activation.pid_env.is_some());
    }

    #[test]
    fn pass_maps_declared_sockets_from_descriptor_three_in_order() {
        // ARRANGE
        let first = bound("api");
        let second = bound("admin");
        let sockets = [first, second];

        // ACT
        let mapped = pass(&sockets).expect("pass mapping");

        // ASSERT
        assert_eq!(mapped.len(), 2);
        assert_eq!(mapped[0].1, 3_i32);
        assert_eq!(mapped[1].1, 4_i32);
        assert_eq!(mapped[0].0.as_raw_fd(), sockets[0].fd.as_raw_fd());
        assert_eq!(mapped[1].0.as_raw_fd(), sockets[1].fd.as_raw_fd());
        assert!(pass(&[]).expect("empty pass mapping").is_empty());
    }

    #[test]
    fn shell_child_receives_two_named_listeners_and_own_pid() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let sockets = [
            socket::bind(declaration(&dir.path().join("api.sock"))).expect("api bind"),
            socket::bind(SocketDeclaration {
                name: "admin".to_owned(),
                path: dir.path().join("admin.sock"),
                mode: None,
                directory_mode: None,
            })
            .expect("admin bind"),
        ];
        let vars = vars(&[
            ("MARKER", "present"),
            ("LISTEN_PID", "999999"),
            ("LISTEN_FDS", "7"),
            ("LISTEN_FDNAMES", "leaked"),
        ]);
        let script = r#"printf '%s|%s|%s|%s|%s|%s|%s' "$MARKER" "$$" "$LISTEN_PID" "$LISTEN_FDS" "$LISTEN_FDNAMES" "$([ -e /proc/self/fd/3 ] && echo open || echo closed)" "$([ -e /proc/self/fd/4 ] && echo open || echo closed)""#;

        // ACT
        let (output, pid, status) = run_shell(&sockets, vars.into_iter(), script);

        // ASSERT
        assert!(status.success(), "shell failed: {status}");
        assert_eq!(output, format!("present|{pid}|{pid}|2|api:admin|open|open"));
    }

    #[test]
    fn shell_child_without_sockets_gets_no_activation_variables_or_descriptor_three() {
        // ARRANGE
        let vars = vars(&[
            ("MARKER", "present"),
            ("LISTEN_PID", "999999"),
            ("LISTEN_FDS", "7"),
            ("LISTEN_FDNAMES", "leaked"),
        ]);
        let script = r#"printf '%s|%s|%s|%s|%s|%s' "$MARKER" "$$" "${LISTEN_PID-unset}" "${LISTEN_FDS-unset}" "${LISTEN_FDNAMES-unset}" "$([ -e /proc/self/fd/3 ] && echo open || echo closed)""#;

        // ACT
        let (output, pid, status) = run_shell(&[], vars.into_iter(), script);

        // ASSERT
        assert!(status.success(), "shell failed: {status}");
        assert_eq!(output, format!("present|{pid}|unset|unset|unset|closed"));
    }
}
