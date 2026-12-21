//! Typed endpoint identity and single-source route metadata.

use crate::route::Method;

/// Typed identity of one `/v1` API endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    /// Server version query.
    Version,
    /// Certificate signing request submission.
    AuthCsrSubmit,
    /// Certificate signing request status.
    AuthCsrStatus,
    /// Pending certificate signing request listing.
    AuthCsrList,
    /// Certificate signing request approval.
    AuthCsrApprove,
    /// Certificate revocation.
    AuthUserRevoke,
    /// Authorized client listing.
    AuthUserList,
    /// Enrollment acknowledgement.
    AuthEnrollmentAck,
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
    PowerReboot,
    /// System shutdown trigger.
    PowerShutdown,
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
    /// Reconcile resource catalog.
    ReconcileCatalog,
    /// Reconcile TOML apply.
    ReconcileApply,
    /// Reconcile collection listing and watch.
    ReconcileList,
    /// Reconcile single resource query.
    ReconcileGet,
    /// Reconcile resource deletion.
    ReconcileDelete,
    /// Reconcile status update.
    ReconcileStatus,
    /// Reconcile finalizers update.
    ReconcileFinalizers,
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
            AuthCsrApprove, AuthCsrList, AuthCsrStatus, AuthCsrSubmit, AuthEnrollmentAck,
            AuthUserList, AuthUserRevoke, Config, ConfigDefault, ConfigHistory, ConfigSnapshot,
            DiskWipe, DiskWipePreview, Disks, Install, InstallPlan, Logs, LogsFollow, PowerReboot,
            PowerShutdown, ReconcileApply, ReconcileCatalog, ReconcileDelete, ReconcileFinalizers,
            ReconcileGet, ReconcileList, ReconcileStatus, Reset, RollbackHistory, Security,
            Services, UpdateApply, UpdatePrepare, UpdateStatus, Version, VmCreate, VmDelete, VmGet,
            VmList, VmSerialLog, VmStart, VmStop, VmUpload,
        };
        use Method::{Delete, Get, Post, Put};

        match self {
            Version => Metadata::new(Get, "/v1/version", &[]),
            AuthCsrSubmit => Metadata::new(Post, "/v1/auth/csrs", &[]),
            AuthCsrStatus => Metadata::new(Get, "/v1/auth/csrs/{fingerprint}", &[]),
            AuthCsrList => Metadata::new(Get, "/v1/auth/csrs", &[]),
            AuthCsrApprove => Metadata::new(Post, "/v1/auth/csrs/{fingerprint}/approve", &[]),
            AuthUserRevoke => Metadata::new(Delete, "/v1/auth/users/{fingerprint}", &[]),
            AuthUserList => Metadata::new(Get, "/v1/auth/users", &[]),
            AuthEnrollmentAck => Metadata::new(Post, "/v1/auth/enrollments/{fingerprint}/ack", &[]),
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
            PowerReboot => Metadata::new(Post, "/v1/power/reboot", &[]),
            PowerShutdown => Metadata::new(Post, "/v1/power/shutdown", &[]),
            VmCreate => Metadata::new(Post, "/v1/vms", &[]),
            VmStart => Metadata::new(Post, "/v1/vms/{vm_id}/start", &[]),
            VmStop => Metadata::new(Post, "/v1/vms/{vm_id}/stop", &[]),
            VmDelete => Metadata::new(Delete, "/v1/vms/{vm_id}", &[]),
            VmGet => Metadata::new(Get, "/v1/vms/{vm_id}", &[]),
            VmList => Metadata::new(Get, "/v1/vms", &[]),
            VmUpload => Metadata::new(Put, "/v1/vms/{vm_id}/files", &["filename"]),
            VmSerialLog => Metadata::new(Get, "/v1/vms/{vm_id}/serial-log", &["tail_lines"]),
            ReconcileCatalog => Metadata::new(Get, "/apis", &[]),
            ReconcileApply => Metadata::new(Post, "/apply", &[]),
            ReconcileList => Metadata::new(
                Get,
                "/apis/{group}/{version}/{collection}",
                &["limit", "continue", "columns", "watch", "from"],
            ),
            ReconcileGet => Metadata::new(
                Get,
                "/apis/{group}/{version}/{collection}/{name}",
                &["columns"],
            ),
            ReconcileDelete => Metadata::new(
                Delete,
                "/apis/{group}/{version}/{collection}/{name}",
                &["uid", "resource_version"],
            ),
            ReconcileStatus => Metadata::new(
                Put,
                "/apis/{group}/{version}/{collection}/{name}/status",
                &["uid", "resource_version"],
            ),
            ReconcileFinalizers => Metadata::new(
                Put,
                "/apis/{group}/{version}/{collection}/{name}/finalizers",
                &["uid", "resource_version"],
            ),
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
            (Endpoint::ReconcileCatalog, Method::Get, "/apis", &[][..]),
            (Endpoint::ReconcileApply, Method::Post, "/apply", &[][..]),
            (
                Endpoint::ReconcileList,
                Method::Get,
                "/apis/{group}/{version}/{collection}",
                &["limit", "continue", "columns", "watch", "from"][..],
            ),
            (
                Endpoint::ReconcileGet,
                Method::Get,
                "/apis/{group}/{version}/{collection}/{name}",
                &["columns"][..],
            ),
            (
                Endpoint::ReconcileDelete,
                Method::Delete,
                "/apis/{group}/{version}/{collection}/{name}",
                &["uid", "resource_version"][..],
            ),
            (
                Endpoint::ReconcileStatus,
                Method::Put,
                "/apis/{group}/{version}/{collection}/{name}/status",
                &["uid", "resource_version"][..],
            ),
            (
                Endpoint::ReconcileFinalizers,
                Method::Put,
                "/apis/{group}/{version}/{collection}/{name}/finalizers",
                &["uid", "resource_version"][..],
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
        assert_eq!(ALL.len(), 43);
        assert_eq!(endpoints.len(), 43, "one endpoint per route");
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
