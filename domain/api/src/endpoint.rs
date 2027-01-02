//! Typed endpoint identity and single-source route metadata.

use crate::route::Method;

/// Typed identity of one `/v1` API endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    /// Server version query.
    Version,
    /// Certificate signing request submission.
    CsrSubmit,
    /// Certificate signing request status.
    CsrStatus,
    /// Pending certificate signing request listing.
    CsrList,
    /// Certificate signing request approval.
    CsrApprove,
    /// Certificate revocation.
    UserRevoke,
    /// Authorized client listing.
    UserList,
    /// Enrollment acknowledgement.
    EnrollmentAck,
    /// Stored log listing.
    Logs,
    /// Live log stream.
    LogsFollow,
    /// Secure Boot state query.
    Security,
    /// Supervised service snapshot.
    Services,
    /// Install plan preflight.
    InstallPlan,
    /// Install execution stream.
    Install,
    /// Update preparation stream.
    UpdatePrepare,
    /// Update apply trigger.
    UpdateApply,
    /// Update status query.
    UpdateStatus,
    /// Disk inventory listing.
    Disks,
    /// Disk wipe preflight preview.
    DiskWipePreview,
    /// Disk wipe execution.
    DiskWipe,
    /// Installed configuration query.
    Config,
    /// Default configuration template.
    ConfigDefault,
    /// Configuration change history.
    ConfigHistory,
    /// Configuration snapshot by update identifier.
    ConfigSnapshot,
    /// Rollback history listing.
    RollbackHistory,
    /// Factory reset trigger.
    Reset,
    /// System reboot trigger.
    Reboot,
    /// System shutdown trigger.
    Shutdown,
    /// Virtual machine creation.
    VmCreate,
    /// Virtual machine start.
    VmStart,
    /// Virtual machine stop.
    VmStop,
    /// Virtual machine deletion.
    VmDelete,
    /// Virtual machine detail query.
    VmGet,
    /// Virtual machine listing.
    VmList,
    /// Virtual machine file upload.
    VmUpload,
    /// Virtual machine serial log query.
    VmSerialLog,
}

impl Endpoint {
    /// Returns the HTTP method accepted by this endpoint.
    #[must_use = "callers need the accepted method to build requests"]
    pub const fn method(self) -> Method {
        self.metadata().method
    }

    /// Returns the exact path pattern of this endpoint.
    #[must_use = "callers need the path pattern to match or build requests"]
    pub const fn pattern(self) -> &'static str {
        self.metadata().pattern
    }

    /// Returns the query parameter keys accepted by this endpoint.
    #[must_use = "callers need the allowed query keys to parse requests"]
    pub const fn allowed_query(self) -> &'static [&'static str] {
        self.metadata().allowed_query
    }

    const fn metadata(self) -> Metadata {
        use Endpoint::{
            Config, ConfigDefault, ConfigHistory, ConfigSnapshot, CsrApprove, CsrList, CsrStatus,
            CsrSubmit, DiskWipe, DiskWipePreview, Disks, EnrollmentAck, Install, InstallPlan, Logs,
            LogsFollow, Reboot, Reset, RollbackHistory, Security, Services, Shutdown, UpdateApply,
            UpdatePrepare, UpdateStatus, UserList, UserRevoke, Version, VmCreate, VmDelete, VmGet,
            VmList, VmSerialLog, VmStart, VmStop, VmUpload,
        };
        use Method::{Delete, Get, Post, Put};

        match self {
            Version => Metadata::new(Get, "/v1/version", &[]),
            CsrSubmit => Metadata::new(Post, "/v1/auth/csrs", &[]),
            CsrStatus => Metadata::new(Get, "/v1/auth/csrs/{fingerprint}", &[]),
            CsrList => Metadata::new(Get, "/v1/auth/csrs", &[]),
            CsrApprove => Metadata::new(Post, "/v1/auth/csrs/{fingerprint}/approve", &[]),
            UserRevoke => Metadata::new(Delete, "/v1/auth/users/{fingerprint}", &[]),
            UserList => Metadata::new(Get, "/v1/auth/users", &[]),
            EnrollmentAck => Metadata::new(Post, "/v1/auth/enrollments/{fingerprint}/ack", &[]),
            Logs => Metadata::new(Get, "/v1/logs", &["service", "tail"]),
            LogsFollow => Metadata::new(Get, "/v1/logs/follow", &["service"]),
            Security => Metadata::new(Get, "/v1/security", &[]),
            Services => Metadata::new(Get, "/v1/services", &[]),
            InstallPlan => Metadata::new(Post, "/v1/install/plan", &[]),
            Install => Metadata::new(Post, "/v1/install", &[]),
            UpdatePrepare => Metadata::new(Post, "/v1/updates/prepare", &[]),
            UpdateApply => Metadata::new(Post, "/v1/updates/{update_id}/apply", &[]),
            UpdateStatus => Metadata::new(Get, "/v1/updates/{update_id}", &[]),
            Disks => Metadata::new(Get, "/v1/disks", &[]),
            DiskWipePreview => Metadata::new(Post, "/v1/disk-wipes/preview", &[]),
            DiskWipe => Metadata::new(Post, "/v1/disk-wipes", &[]),
            Config => Metadata::new(Get, "/v1/config", &[]),
            ConfigDefault => Metadata::new(Get, "/v1/config/default", &[]),
            ConfigHistory => Metadata::new(Get, "/v1/config/history", &["limit"]),
            ConfigSnapshot => Metadata::new(Get, "/v1/config/snapshots/{update_id}", &[]),
            RollbackHistory => Metadata::new(Get, "/v1/rollback/history", &["limit"]),
            Reset => Metadata::new(Post, "/v1/reset", &[]),
            Reboot => Metadata::new(Post, "/v1/power/reboot", &[]),
            Shutdown => Metadata::new(Post, "/v1/power/shutdown", &[]),
            VmCreate => Metadata::new(Post, "/v1/vms", &[]),
            VmStart => Metadata::new(Post, "/v1/vms/{vm_id}/start", &[]),
            VmStop => Metadata::new(Post, "/v1/vms/{vm_id}/stop", &[]),
            VmDelete => Metadata::new(Delete, "/v1/vms/{vm_id}", &[]),
            VmGet => Metadata::new(Get, "/v1/vms/{vm_id}", &[]),
            VmList => Metadata::new(Get, "/v1/vms", &[]),
            VmUpload => Metadata::new(Put, "/v1/vms/{vm_id}/files", &["filename"]),
            VmSerialLog => Metadata::new(Get, "/v1/vms/{vm_id}/serial-log", &["tail_lines"]),
        }
    }
}

struct Metadata {
    method: Method,
    pattern: &'static str,
    allowed_query: &'static [&'static str],
}

impl Metadata {
    const fn new(
        method: Method,
        pattern: &'static str,
        allowed_query: &'static [&'static str],
    ) -> Self {
        Self {
            method,
            pattern,
            allowed_query,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Endpoint;
    use crate::route::{ALL, Method};

    #[test]
    fn metadata_methods_patterns_and_queries_are_exact() {
        // ARRANGE
        let cases = [
            (
                Endpoint::Logs,
                Method::Get,
                "/v1/logs",
                &["service", "tail"][..],
            ),
            (
                Endpoint::LogsFollow,
                Method::Get,
                "/v1/logs/follow",
                &["service"][..],
            ),
            (
                Endpoint::ConfigHistory,
                Method::Get,
                "/v1/config/history",
                &["limit"][..],
            ),
            (
                Endpoint::RollbackHistory,
                Method::Get,
                "/v1/rollback/history",
                &["limit"][..],
            ),
            (
                Endpoint::VmUpload,
                Method::Put,
                "/v1/vms/{vm_id}/files",
                &["filename"][..],
            ),
            (
                Endpoint::VmSerialLog,
                Method::Get,
                "/v1/vms/{vm_id}/serial-log",
                &["tail_lines"][..],
            ),
            (Endpoint::Version, Method::Get, "/v1/version", &[][..]),
            (Endpoint::Reboot, Method::Post, "/v1/power/reboot", &[][..]),
            (
                Endpoint::Shutdown,
                Method::Post,
                "/v1/power/shutdown",
                &[][..],
            ),
        ];

        let expected: Vec<(Endpoint, Method, &str, &[&str])> = cases.to_vec();

        // ACT
        let actual: Vec<(Endpoint, Method, &str, &[&str])> = cases
            .into_iter()
            .map(|(endpoint, _, _, _)| {
                (
                    endpoint,
                    endpoint.method(),
                    endpoint.pattern(),
                    endpoint.allowed_query(),
                )
            })
            .collect();

        // ASSERT
        assert_eq!(actual, expected);
    }

    #[test]
    fn route_table_uses_endpoint_metadata_for_every_route() {
        // ARRANGE
        let mut endpoints = Vec::new();

        // ACT
        for route in ALL {
            endpoints.push(route.endpoint);
        }

        // ASSERT
        assert_eq!(ALL.len(), 36);
        assert_eq!(endpoints.len(), 36, "one endpoint per route");
        for route in ALL {
            assert_eq!(route.method, route.endpoint.method());
            assert_eq!(route.pattern, route.endpoint.pattern());
        }
        for (index, endpoint) in endpoints.iter().enumerate() {
            assert!(
                !endpoints
                    .iter()
                    .skip(index.saturating_add(1))
                    .any(|other| other == endpoint),
                "duplicate endpoint {endpoint:?}"
            );
        }
    }
}
