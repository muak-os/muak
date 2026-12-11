//! Integration tests for the unprivileged user namespace.

#![cfg(all(feature = "namespaces", feature = "spawn"))]

extern crate alloc;

mod common;

#[cfg(test)]
mod tests {
    use alloc::ffi::CString;
    use core::ffi::CStr;
    use std::io::Read as _;
    use std::os::fd::AsFd as _;
    use std::os::unix::process::ExitStatusExt as _;
    use std::path::Path;

    use sandbox::credentials::Id;
    use sandbox::namespace::Set;
    use sandbox::policy::Policy;
    use sandbox::probe::Capabilities;
    use sandbox::spawn::{self, Cmd};
    use sandbox::userns::Map;

    use crate::common;

    fn namespaced() -> Policy<'static> {
        Policy::new()
            .id(Id::inherit())
            .namespaces(Set::MOUNT.insert(Set::USER).insert(Set::PID))
            .userns(Map::root_to(common::uid(), common::gid()))
    }

    // Capabilities the kernel is asked about only through the policy requirements, so the probe does not decide whether these tests run.
    fn capabilities() -> Capabilities {
        Capabilities::MOUNT_NS
            .insert(Capabilities::PID_NS)
            .insert(Capabilities::USER_NS)
            .insert(Capabilities::UNPRIV_USER_NS)
    }

    fn run(policy: &Policy<'_>, argv: &[&CStr]) -> (Option<i32>, String) {
        let (mut reader, writer) = std::io::pipe().unwrap();
        let mut output = String::new();
        let resolved = policy
            .resolve(&capabilities())
            .expect("the policy must resolve");
        let child = {
            let cmd = Cmd::new(c"/bin/sh", argv, &[]).stdout(writer.as_fd());
            spawn::run(&resolved, &cmd, None).expect("the child must spawn")
        };
        // The pipe is drained before the child is reaped, so a child writing more than the pipe buffer cannot block forever.
        drop(writer);
        reader.read_to_string(&mut output).unwrap();
        let status = child.wait().expect("the child must be waited on");

        (status.code(), output)
    }

    #[test]
    fn the_child_is_root_inside_the_user_namespace() {
        // ARRANGE
        let policy = namespaced();
        let argv = [c"/bin/sh", c"-c", c"/bin/id -u; /bin/id -g"];

        // ACT
        let (status, output) = run(&policy, &argv);

        // ASSERT
        assert_eq!(status, Some(0_i32), "the child failed: {output}");
        let mut lines = output.lines();
        assert_eq!(
            lines.next(),
            Some("0"),
            "uid inside the namespace: {output}"
        );
        assert_eq!(
            lines.next(),
            Some("0"),
            "gid inside the namespace: {output}"
        );
    }

    #[test]
    fn the_map_covers_container_root_only() {
        // ARRANGE
        let policy = namespaced();
        let host_uid = common::uid().to_string();
        let argv = [
            c"/bin/sh",
            c"-c",
            c"/bin/cat /proc/self/uid_map; echo end; /bin/cat /proc/self/setgroups",
        ];

        // ACT
        let (status, output) = run(&policy, &argv);

        // ASSERT
        assert_eq!(status, Some(0_i32), "the child failed: {output}");
        let mut lines = output.lines();
        let mapping = lines.next().unwrap_or_default();
        let fields: Vec<&str> = mapping.split_whitespace().collect();
        assert_eq!(
            fields,
            ["0", host_uid.as_str(), "1"],
            "unexpected mapping {mapping:?}"
        );
        assert_eq!(
            lines.next(),
            Some("end"),
            "the map holds more than one line: {output}"
        );
        assert_eq!(
            lines.next(),
            Some("deny"),
            "the group list is not frozen: {output}"
        );
    }

    #[test]
    fn without_the_user_namespace_the_child_keeps_the_calling_uid() {
        // ARRANGE
        // No kind of the set survives on its own here: an unprivileged caller cannot unshare the mount namespace and cannot create a PID namespace without a user namespace.
        let policy = Policy::new()
            .id(common::identity())
            .namespaces(Set::empty());
        let host_uid = common::uid().to_string();
        let argv = [c"/bin/sh", c"-c", c"/bin/id -u"];

        // ACT
        let (status, output) = run(&policy, &argv);

        // ASSERT
        assert_eq!(status, Some(0_i32), "the child failed: {output}");
        assert_eq!(output.trim_end(), host_uid, "the identity changed anyway");
    }

    #[test]
    fn a_device_node_cannot_be_created_inside_the_namespace() {
        // ARRANGE
        // Device creation needs the capability in the user namespace that owns the superblock, which stays the initial one for the shared temporary directory.
        if !Path::new("/usr/bin/mknod").exists() {
            println!("skipping: /usr/bin/mknod is missing");
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let probe = directory.path().join("sandbox-userns-probe");
        let script = CString::new(format!(
            "/usr/bin/mknod {} c 1 3 2>&1; echo \"status=$?\"",
            probe.display()
        ))
        .unwrap();
        let policy = namespaced();
        let argv = [c"/bin/sh", c"-c", script.as_c_str()];

        // ACT
        let (_status, output) = run(&policy, &argv);

        // ASSERT
        let reported = output
            .lines()
            .find_map(|line| line.strip_prefix("status="))
            .unwrap_or_else(|| panic!("mknod did not report a status: {output}"));
        let mknod = reported
            .trim()
            .parse::<i32>()
            .unwrap_or_else(|_error| panic!("mknod status {reported:?} is not a number: {output}"));
        assert_ne!(mknod, 0_i32, "mknod did not report a refusal: {output}");
        assert!(
            output.contains("Operation not permitted"),
            "mknod failed for another reason: {output}"
        );
        assert!(!probe.exists(), "the probe path was left behind");
    }

    #[test]
    fn the_child_is_process_one_of_the_pid_namespace() {
        // ARRANGE
        let policy = namespaced();
        let argv = [c"/bin/sh", c"-c", c"echo $$"];

        // ACT
        let (status, output) = run(&policy, &argv);

        // ASSERT
        assert_eq!(status, Some(0_i32), "the child failed: {output}");
        assert_eq!(output.trim_end(), "1", "the child is not process one");
    }

    #[test]
    fn process_one_drops_a_signal_it_has_no_handler_for() {
        // ARRANGE
        let policy = Policy::new()
            .id(Id::inherit())
            .namespaces(Set::USER.insert(Set::PID))
            .userns(Map::root_to(common::uid(), common::gid()));
        let resolved = policy
            .resolve(&capabilities())
            .expect("the policy must resolve");
        let argv = [c"/bin/sh", c"-c", c"sleep 60"];
        let child = {
            let cmd = Cmd::new(c"/bin/sh", &argv, &[]);
            spawn::run(&resolved, &cmd, None).expect("the child must spawn")
        };

        // ACT
        child
            .signal(spawn::Signal::TERM)
            .expect("the signal must be accepted");
        // SAFETY: signal zero only asks the kernel whether the process named by the integer still exists.
        let alive = unsafe { libc::kill(child.pid().as_raw_nonzero().get(), 0_i32) } == 0_i32;
        child.kill().expect("the kill must be accepted");
        let status = child.wait().expect("the child must be waited on");

        // ASSERT
        assert!(
            alive,
            "process one stopped on a signal it has no handler for"
        );
        assert_eq!(
            status.signal(),
            Some(libc::SIGKILL),
            "the kill did not stop process one: {status:?}"
        );
    }
}
