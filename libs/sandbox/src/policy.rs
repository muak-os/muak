//! The policy a workload is spawned under.

use std::path::Path;

use crate::credentials::{Caps, Id};
use crate::limits::Limits;
use crate::probe::Capabilities;
use crate::resolve::Requirements;
use crate::{cgroup, mount, namespace, userns};

/// Everything a child is configured with before exec.
#[derive(Clone, Debug)]
pub struct Policy<'a> {
    pub(crate) id: Id<'a>,
    pub(crate) caps: Option<Caps>,
    pub(crate) limits: Limits,
    pub(crate) no_new_privs: bool,
    pub(crate) namespaces: namespace::Set,
    pub(crate) userns: Option<userns::Map>,
    pub(crate) mounts: &'a [mount::Entry<'a>],
    pub(crate) rootfs: Option<&'a Path>,
    pub(crate) cgroup: cgroup::Limits,
}

impl<'a> Policy<'a> {
    /// Returns a policy that keeps the root identity and changes nothing.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn new() -> Self {
        Self {
            id: Id::root(),
            caps: None,
            limits: Limits::new(),
            no_new_privs: false,
            namespaces: namespace::Set::empty(),
            userns: None,
            mounts: &[],
            rootfs: None,
            cgroup: cgroup::Limits::new(),
        }
    }

    /// Returns this policy with `id` as the child identity.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn id(mut self, id: Id<'a>) -> Self {
        self.id = id;
        self
    }

    /// Returns this policy keeping exactly `caps`.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn caps(mut self, caps: Caps) -> Self {
        self.caps = Some(caps);
        self
    }

    /// Returns this policy applying `limits` before exec.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Returns this policy setting `PR_SET_NO_NEW_PRIVS` in the child.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn no_new_privs(mut self) -> Self {
        self.no_new_privs = true;
        self
    }

    /// Returns this policy unsharing exactly `namespaces` in the child.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn namespaces(mut self, namespaces: namespace::Set) -> Self {
        self.namespaces = namespaces;
        self
    }

    /// Returns this policy mapping container root through `map` in a user namespace.
    ///
    /// A mapped child keeps the supplementary groups of its parent, and those group identities still carry their host access: the map freezes the list, so the child can never drop it, which is why [`Id::groups`] is refused and the policy has to use [`Id::inherit`]. Drop the groups in the parent before spawning when the workload must not keep them.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn userns(mut self, map: userns::Map) -> Self {
        self.userns = Some(map);
        self
    }

    /// Returns this policy mounting `entries` in the child, in order.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn mounts(mut self, entries: &'a [mount::Entry<'a>]) -> Self {
        self.mounts = entries;
        self
    }

    /// Returns this policy switching the child into `root` before exec.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn rootfs(mut self, root: &'a Path) -> Self {
        self.rootfs = Some(root);
        self
    }

    /// Returns this policy applying `limits` to the cgroup the child is born in.
    #[must_use = "the policy is the value the caller asked for"]
    pub const fn cgroup(mut self, limits: cgroup::Limits) -> Self {
        self.cgroup = limits;
        self
    }

    /// Returns the kernel facilities this policy needs.
    #[must_use = "the requirements are what the caller resolves"]
    pub fn requirements(&self) -> Requirements {
        let mut requirements = if self.caps.is_some() {
            Requirements::new()
                .require(Capabilities::CAPSET)
                .require(Capabilities::CAP_BOUNDING)
        } else {
            Requirements::new()
        };
        for kind in self.namespaces.flags() {
            requirements = requirements.require(namespace_requirement(kind));
        }
        if self.userns.is_some() {
            requirements = requirements
                .require(Capabilities::USER_NS)
                .require(Capabilities::UNPRIV_USER_NS);
        }
        if !self.mounts.is_empty() {
            requirements = requirements.require(Capabilities::MOUNT_NS);
            let filesystems = self
                .mounts
                .iter()
                .filter_map(|entry| source_requirement(entry.source));
            requirements = filesystems.fold(requirements, Requirements::require);
        }
        if self.rootfs.is_some() {
            requirements = requirements
                .require(Capabilities::MOUNT_NS)
                .require(Capabilities::PIVOT_ROOT);
        }
        if self.cgroup.requested() {
            requirements = requirements.require(Capabilities::CGROUP_V2);
        }

        requirements
    }
}

impl Default for Policy<'_> {
    fn default() -> Self {
        Self::new()
    }
}

const fn namespace_requirement(kind: namespace::Set) -> Capabilities {
    match kind {
        namespace::Set::MOUNT => Capabilities::MOUNT_NS,
        namespace::Set::NETWORK => Capabilities::NET_NS,
        namespace::Set::IPC => Capabilities::IPC_NS,
        namespace::Set::UTS => Capabilities::UTS_NS,
        namespace::Set::CGROUP => Capabilities::CGROUP_NS,
        namespace::Set::USER => Capabilities::USER_NS,
        namespace::Set::PID => Capabilities::PID_NS,
        _ => Capabilities::empty(),
    }
}

const fn source_requirement(source: mount::Source<'_>) -> Option<Capabilities> {
    match source {
        mount::Source::Bind(_) | mount::Source::BindReadOnly(_) => None,
        mount::Source::Tmpfs => Some(Capabilities::TMPFS),
        mount::Source::Proc => Some(Capabilities::PROC),
        mount::Source::Sysfs => Some(Capabilities::SYSFS),
        mount::Source::Devpts => Some(Capabilities::DEVPTS),
    }
}
