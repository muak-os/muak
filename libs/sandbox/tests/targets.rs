//! Integration tests for mount targets built in an unprivileged user namespace.

#![cfg(all(
    feature = "spawn",
    feature = "probe",
    feature = "namespaces",
    feature = "mounts"
))]

extern crate alloc;

mod common;

#[cfg(test)]
mod tests {
    use alloc::ffi::CString;
    use std::fs;
    use std::io::Read as _;
    use std::os::fd::AsFd as _;
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
    use std::path::Path;

    use sandbox::credentials::Id;
    use sandbox::error::{Mechanism, SandboxError};
    use sandbox::mount::{Entry, Flags, Source};
    use sandbox::namespace::Set;
    use sandbox::policy::Policy;
    use sandbox::probe::{self, Capabilities};
    use sandbox::resolve::Resolved;
    use sandbox::spawn::{self, Child, Cmd};
    use sandbox::userns::Map;

    use crate::common;

    fn unprivileged_namespaces() -> bool {
        if probe::current().contains(Capabilities::UNPRIV_USER_NS) {
            return true;
        }
        println!("skipping: this kernel does not allow unprivileged user namespaces");

        false
    }

    fn confined<'a>(entries: &'a [Entry<'a>]) -> Policy<'a> {
        Policy::new()
            .id(Id::inherit())
            .namespaces(Set::MOUNT.insert(Set::USER).insert(Set::PID))
            .userns(Map::root_to(common::uid(), common::gid()))
            .mounts(entries)
    }

    fn resolved<'a>(policy: &'a Policy<'a>) -> Resolved<'a> {
        policy
            .resolve(&probe::current())
            .expect("the policy must resolve on this host")
    }

    // These helpers stay local because tests/mounts.rs is gated on the opt-in rootfs feature, so a shared copy would be dead code in the other test binaries.
    // Runs `cmd` under `resolved`, turning a kernel refusal of a namespace or mount step into a skip.
    fn run(resolved: Resolved<'_>, cmd: &Cmd<'_>) -> Option<Child> {
        match spawn::run(&resolved, cmd, None) {
            Ok(child) => Some(child),
            Err(error) if refused(&error) => {
                println!("skipping: the kernel refused the sandbox: {error}");
                None
            }
            Err(error) => panic!("the child must spawn: {error:?}"),
        }
    }

    fn refused(error: &SandboxError) -> bool {
        matches!(
            error,
            SandboxError::Denied {
                mechanism: Mechanism::Namespaces | Mechanism::Mounts,
                source,
            } if matches!(source.raw(), libc::EPERM | libc::EACCES)
        )
    }

    // Runs `/bin/cat /proc/self/mountinfo` in the child and returns what the child sees.
    fn mountinfo(resolved: Resolved<'_>) -> Option<String> {
        let argv = [c"/bin/cat", c"/proc/self/mountinfo"];
        let (mut reader, writer) = std::io::pipe().unwrap();
        let cmd = Cmd::new(c"/bin/cat", &argv, &[]).stdout(writer.as_fd());
        let child = run(resolved, &cmd)?;
        let status = child.wait().expect("the child must be waited on");
        drop(writer);
        let mut output = String::new();
        reader.read_to_string(&mut output).unwrap();
        assert_eq!(status.code(), Some(0_i32), "the child failed: {status:?}");

        Some(output)
    }

    fn mount_point_of(line: &str) -> &str {
        line.split_whitespace().nth(4).unwrap_or_default()
    }

    #[test]
    fn a_missing_directory_target_is_created_before_the_mount() {
        // ARRANGE
        if !unprivileged_namespaces() {
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let target = work.path().join("missing").join("etc");
        let entries = [Entry {
            source: Source::Bind(Path::new("/etc")),
            target: &target,
            data: None,
            flags: Flags::new(),
        }];
        let policy = confined(&entries);
        let resolved = resolved(&policy);
        assert!(!target.exists(), "the target already exists");

        // ACT
        let Some(table) = mountinfo(resolved) else {
            return;
        };

        // ASSERT
        let mount_point = target.to_str().unwrap();
        assert!(
            table
                .lines()
                .any(|line| mount_point_of(line) == mount_point),
            "the child mounted nothing at {mount_point}: {table}"
        );
        assert!(
            target.is_dir(),
            "the child did not create the target directory on disk"
        );
        let owner = fs::metadata(&target).unwrap();
        assert_eq!(
            Id::new(owner.uid(), owner.gid()),
            common::identity(),
            "the target is not owned by the calling identity"
        );
    }

    #[test]
    fn a_device_bind_can_be_opened_inside_the_namespace() {
        // ARRANGE
        if !unprivileged_namespaces() {
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let target = work.path().join("null");
        let entries = [Entry::device(Path::new("/dev/null"), &target)];
        let policy = confined(&entries);
        let resolved = resolved(&policy);
        let script = CString::new(format!("printf x > {}", target.display())).unwrap();
        let argv = [c"/bin/sh", c"-c", script.as_c_str()];

        // ACT
        let Some(child) = run(resolved, &Cmd::new(c"/bin/sh", &argv, &[])) else {
            return;
        };
        let status = child.wait().expect("the child must be waited on");

        // ASSERT
        assert_eq!(
            status.code(),
            Some(0_i32),
            "the child cannot write through the bound device node: {status:?}"
        );
        let Some(table) = mountinfo(resolved) else {
            return;
        };
        let mount_point = target.to_str().unwrap();
        assert!(
            table
                .lines()
                .any(|line| mount_point_of(line) == mount_point),
            "the child did not bind the device node at {mount_point}: {table}"
        );
    }

    #[test]
    fn a_device_bind_with_the_default_flags_cannot_be_opened() {
        // ARRANGE
        if !unprivileged_namespaces() {
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let target = work.path().join("null");
        let entries = [Entry {
            source: Source::Bind(Path::new("/dev/null")),
            target: &target,
            data: None,
            flags: Flags::new(),
        }];
        let policy = confined(&entries);
        let resolved = resolved(&policy);
        let script = CString::new(format!("printf x > {}", target.display())).unwrap();
        let argv = [c"/bin/sh", c"-c", script.as_c_str()];

        // ACT
        let Some(child) = run(resolved, &Cmd::new(c"/bin/sh", &argv, &[])) else {
            return;
        };
        let status = child.wait().expect("the child must be waited on");

        // ASSERT
        assert!(
            !status.success(),
            "the nodev bind stayed usable, so device() is not what makes it work"
        );
        let placeholder = fs::metadata(&target).expect("the target must exist");
        assert!(
            placeholder.is_file(),
            "the target is not the placeholder file"
        );
        assert_eq!(placeholder.len(), 0, "the unusable node accepted a write");
    }

    #[test]
    fn a_symlink_intermediate_component_is_refused() {
        // ARRANGE
        if !unprivileged_namespaces() {
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let victim = work.path().join("victim");
        fs::create_dir_all(&victim).unwrap();
        let link = work.path().join("link");
        symlink(&victim, &link).unwrap();
        let target = link.join("created");
        let entries = [Entry {
            source: Source::Bind(Path::new("/etc")),
            target: &target,
            data: None,
            flags: Flags::new(),
        }];
        let policy = confined(&entries);
        let resolved = resolved(&policy);
        let argv = [c"/bin/cat", c"/proc/self/mountinfo"];

        // ACT
        let outcome = spawn::run(&resolved, &Cmd::new(c"/bin/cat", &argv, &[]), None);

        // ASSERT
        match outcome {
            Err(SandboxError::Denied {
                mechanism: Mechanism::Mounts,
                source,
            }) => assert!(
                matches!(source.raw(), libc::ENOTDIR | libc::ELOOP),
                "the walk failed for another reason: {source}"
            ),
            Err(error) if refused(&error) => {
                println!("skipping: the kernel refused the sandbox: {error}");
                return;
            }
            other => panic!("expected the mount step to refuse the symlink, got {other:?}"),
        }
        assert_eq!(
            fs::read_dir(&victim).unwrap().count(),
            0,
            "the walk wrote through the symlink into the victim directory"
        );
    }

    #[test]
    fn an_existing_directory_target_is_kept() {
        // ARRANGE
        if !unprivileged_namespaces() {
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let target = work.path().join("target");
        fs::create_dir_all(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
        let marker = target.join("marker");
        fs::write(&marker, b"kept").unwrap();
        let before = fs::metadata(&target).unwrap();
        let entries = [Entry {
            source: Source::Bind(Path::new("/etc")),
            target: &target,
            data: None,
            flags: Flags::new(),
        }];
        let policy = confined(&entries);
        let resolved = resolved(&policy);

        // ACT
        let Some(table) = mountinfo(resolved) else {
            return;
        };

        // ASSERT
        let mount_point = target.to_str().unwrap();
        assert!(
            table
                .lines()
                .any(|line| mount_point_of(line) == mount_point),
            "the child mounted nothing at {mount_point}: {table}"
        );
        let after = fs::metadata(&target).unwrap();
        assert_eq!(after.ino(), before.ino(), "the target was recreated");
        assert_eq!(
            after.permissions().mode() & 0o777,
            0o700,
            "the target permissions changed"
        );
        assert_eq!(
            fs::read(&marker).unwrap(),
            b"kept",
            "the target contents were lost"
        );
    }
}
