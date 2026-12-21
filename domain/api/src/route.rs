//! Static route table, access metadata, and transport-neutral path matcher.

use Access::{MaintenanceOr, Permission, Public};
use Service::{Auth, Log, Provision, Reconcile, Security, ServiceState, Version, Vm};

use crate::endpoint::Endpoint;

const MAX_PARAMS: usize = 4;

/// Complete static route table for API version `/v1`.
#[rustfmt::skip]
pub const ALL: &[Route] = &[
    route(Endpoint::Version, Version, Public),
    route(Endpoint::AuthCsrSubmit, Auth, Public),
    route(Endpoint::AuthCsrStatus, Auth, Public),
    route(Endpoint::AuthCsrList, Auth, Permission("auth:manage")),
    route(Endpoint::AuthCsrApprove, Auth, Permission("auth:manage")),
    route(Endpoint::AuthUserRevoke, Auth, Permission("auth:manage")),
    route(Endpoint::AuthUserList, Auth, Permission("auth:manage")),
    route(Endpoint::AuthEnrollmentAck, Auth, Public),
    route(Endpoint::Logs, Log, MaintenanceOr("system:read")),
    route(Endpoint::LogsFollow, Log, MaintenanceOr("system:read")),
    route(Endpoint::Security, Security, Permission("security:read")),
    route(Endpoint::Services, ServiceState, Permission("system:read")),
    route(Endpoint::InstallPlan, Provision, MaintenanceOr("admin")),
    route(Endpoint::Install, Provision, MaintenanceOr("admin")),
    route(Endpoint::UpdatePrepare, Provision, Permission("system:update")),
    route(Endpoint::UpdateApply, Provision, Permission("system:update")),
    route(Endpoint::UpdateStatus, Provision, Permission("system:read")),
    route(Endpoint::Disks, Provision, MaintenanceOr("system:read")),
    route(Endpoint::DiskWipePreview, Provision, MaintenanceOr("admin")),
    route(Endpoint::DiskWipe, Provision, MaintenanceOr("admin")),
    route(Endpoint::Config, Provision, Permission("system:read")),
    route(Endpoint::ConfigDefault, Provision, MaintenanceOr("system:read")),
    route(Endpoint::ConfigHistory, Provision, Permission("system:read")),
    route(Endpoint::ConfigSnapshot, Provision, Permission("system:read")),
    route(Endpoint::RollbackHistory, Provision, Permission("system:read")),
    route(Endpoint::Reset, Provision, Permission("admin")),
    route(Endpoint::PowerReboot, Provision, MaintenanceOr("admin")),
    route(Endpoint::PowerShutdown, Provision, Permission("admin")),
    route(Endpoint::VmCreate, Vm, Permission("vm:create")),
    route(Endpoint::VmStart, Vm, Permission("vm:start")),
    route(Endpoint::VmStop, Vm, Permission("vm:stop")),
    route(Endpoint::VmDelete, Vm, Permission("vm:delete")),
    route(Endpoint::VmGet, Vm, Permission("vm:read")),
    route(Endpoint::VmList, Vm, Permission("vm:read")),
    route(Endpoint::VmUpload, Vm, Permission("vm:upload")),
    route(Endpoint::VmSerialLog, Vm, Permission("vm:read")),
    route(Endpoint::ReconcileCatalog, Reconcile, Permission("system:read")),
    route(Endpoint::ReconcileApply, Reconcile, Permission("system:update")),
    route(Endpoint::ReconcileList, Reconcile, Permission("system:read")),
    route(Endpoint::ReconcileGet, Reconcile, Permission("system:read")),
    route(Endpoint::ReconcileDelete, Reconcile, Permission("system:update")),
    route(Endpoint::ReconcileStatus, Reconcile, Permission("system:update")),
    route(Endpoint::ReconcileFinalizers, Reconcile, Permission("system:update")),
];

/// HTTP method accepted by an API route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// HTTP GET method.
    Get,
    /// HTTP POST method.
    Post,
    /// HTTP PUT method.
    Put,
    /// HTTP DELETE method.
    Delete,
}

impl Method {
    /// Parses uppercase HTTP method names GET, POST, PUT, DELETE.
    #[must_use = "callers need the parsed method to resolve routes"]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "GET" => Some(Self::Get),
            "POST" => Some(Self::Post),
            "PUT" => Some(Self::Put),
            "DELETE" => Some(Self::Delete),
            _ => None,
        }
    }
}

/// Backend service that owns an API route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// Authentication service handled by provisiond.
    Auth,
    /// Log service handled by granola.
    Log,
    /// Provisioning service handled by provisiond.
    Provision,
    /// Security service handled by provisiond.
    Security,
    /// Service state service handled by granola.
    ServiceState,
    /// Version service handled by provisiond.
    Version,
    /// Virtual machine service handled by workloadd.
    Vm,
    /// Reconcile resource service handled by reconciled.
    Reconcile,
}

/// Access requirement of an API route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Route is available without authentication.
    Public,
    /// Route requires a certificate with the given permission.
    Permission(&'static str),
    /// Route allows unauthenticated access in maintenance mode, or requires
    /// the given permission when installed.
    MaintenanceOr(&'static str),
}

/// Metadata describing one API route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    /// Typed endpoint identity served by the route.
    pub endpoint: Endpoint,
    /// Accepted HTTP method.
    pub method: Method,
    /// Exact path pattern with optional `{name}` placeholder segments.
    pub pattern: &'static str,
    /// Backend service that serves the route.
    pub service: Service,
    /// Access rule enforced for the route.
    pub access: Access,
}

/// Result of resolving a method and path against [`ALL`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup<'a> {
    /// A route matched the request method and path.
    Found {
        /// Matched route metadata.
        route: &'static Route,
        /// Borrowed raw path parameters from the request path.
        params: Params<'a>,
    },
    /// The path is known but does not accept the requested method.
    MethodNotAllowed,
    /// No route matches the path.
    NotFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Param<'a> {
    name: &'static str,
    value: &'a str,
}

/// Raw percent-encoded path parameters borrowed from the request path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params<'a> {
    entries: [Param<'a>; MAX_PARAMS],
    len: usize,
}

impl<'a> Params<'a> {
    const fn empty() -> Self {
        Self {
            entries: [Param {
                name: "",
                value: "",
            }; MAX_PARAMS],
            len: 0,
        }
    }

    /// Returns the raw path segment for the named placeholder.
    #[must_use = "callers must handle whether the named parameter exists"]
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.entries
            .iter()
            .take(self.len)
            .find_map(|entry| (entry.name == name).then_some(entry.value))
    }
}

/// Resolves a method and path against the static route table.
#[must_use = "callers must handle the route lookup result"]
pub fn resolve(method: Method, path: &str) -> Lookup<'_> {
    for route in ALL {
        if route.method == method
            && let Some(params) = match_pattern(route.pattern, path)
        {
            return Lookup::Found { route, params };
        }
    }
    unmatched(path)
}

/// Resolves a raw method name and path, preserving `NotFound` and
/// `MethodNotAllowed` semantics for unsupported method names.
#[must_use = "callers must handle the route lookup result"]
pub fn resolve_request<'a>(method_text: &str, path: &'a str) -> Lookup<'a> {
    if let Some(method) = Method::parse(method_text) {
        return resolve(method, path);
    }
    unmatched(path)
}

/// Returns the placeholder name when a path segment is a `{name}` token.
#[must_use = "callers need the placeholder name to match or build paths"]
pub fn placeholder(segment: &str) -> Option<&str> {
    let rest = segment.strip_prefix('{')?;
    rest.strip_suffix('}')
}

const fn route(endpoint: Endpoint, service: Service, access: Access) -> Route {
    Route {
        endpoint,
        method: endpoint.method(),
        pattern: endpoint.pattern(),
        service,
        access,
    }
}

fn unmatched(path: &str) -> Lookup<'_> {
    let exists = ALL
        .iter()
        .any(|route| match_pattern(route.pattern, path).is_some());

    if exists {
        Lookup::MethodNotAllowed
    } else {
        Lookup::NotFound
    }
}

fn match_pattern<'a>(pattern: &'static str, path: &'a str) -> Option<Params<'a>> {
    let mut pattern_segments = pattern.split('/');
    let mut path_segments = path.split('/');
    let mut params = Params::empty();
    loop {
        let (pattern_segment, path_segment) = match (pattern_segments.next(), path_segments.next())
        {
            (None, None) => return Some(params),
            (Some(pattern_segment), Some(path_segment)) => (pattern_segment, path_segment),
            _ => return None,
        };
        if let Some(name) = placeholder(pattern_segment) {
            let value = non_empty(path_segment)?;
            let entry = params.entries.get_mut(params.len)?;
            *entry = Param { name, value };
            params.len = params.len.checked_add(1)?;
            continue;
        }
        if pattern_segment != path_segment {
            return None;
        }
    }
}

fn non_empty(segment: &str) -> Option<&str> {
    (!segment.is_empty()).then_some(segment)
}

#[cfg(test)]
mod tests {
    use config::permission::Permission;

    use super::{ALL, Access, Lookup, Method, Route, Service};
    use crate::endpoint::Endpoint;

    const EXPECTED_PERMISSIONS: [&str; 11] = [
        "admin",
        "auth:manage",
        "security:read",
        "system:read",
        "system:update",
        "vm:create",
        "vm:delete",
        "vm:read",
        "vm:start",
        "vm:stop",
        "vm:upload",
    ];

    const EXPECTED_PUBLIC_ROUTES: [(Method, &str); 4] = [
        (Method::Get, "/v1/version"),
        (Method::Post, "/v1/auth/csrs"),
        (Method::Get, "/v1/auth/csrs/{fingerprint}"),
        (Method::Post, "/v1/auth/enrollments/{fingerprint}/ack"),
    ];

    const fn route_entry(
        endpoint: Endpoint,
        method: Method,
        pattern: &'static str,
        service: Service,
        access: Access,
    ) -> Route {
        Route {
            endpoint,
            method,
            pattern,
            service,
            access,
        }
    }

    #[rustfmt::skip]
    fn expected_routes() -> Vec<Route> {
        use Access::Public;
        use Endpoint::{
            AuthCsrApprove, AuthCsrList, AuthCsrStatus, AuthCsrSubmit, AuthEnrollmentAck,
            AuthUserList, AuthUserRevoke, Config, ConfigDefault, ConfigHistory, ConfigSnapshot,
            Disks, DiskWipe, DiskWipePreview, Install, InstallPlan, Logs, LogsFollow, PowerReboot,
            PowerShutdown, ReconcileApply, ReconcileCatalog, ReconcileDelete, ReconcileFinalizers,
            ReconcileGet, ReconcileList, ReconcileStatus, Reset, RollbackHistory, Security,
            Services, UpdateApply, UpdatePrepare, UpdateStatus, Version, VmCreate, VmDelete, VmGet,
            VmList, VmSerialLog, VmStart, VmStop, VmUpload,
        };
        use Method::{Delete, Get, Post, Put};
        use Service::{
            Auth, Log, Provision, Reconcile, Security as SecurityService, ServiceState,
            Version as VersionService, Vm,
        };

        vec![
            route_entry(Version, Get, "/v1/version", VersionService, Public),
            route_entry(AuthCsrSubmit, Post, "/v1/auth/csrs", Auth, Public),
            route_entry(AuthCsrStatus, Get, "/v1/auth/csrs/{fingerprint}", Auth, Public),
            route_entry(AuthCsrList, Get, "/v1/auth/csrs", Auth, Access::Permission("auth:manage")),
            route_entry(AuthCsrApprove, Post, "/v1/auth/csrs/{fingerprint}/approve", Auth, Access::Permission("auth:manage")),
            route_entry(AuthUserRevoke, Delete, "/v1/auth/users/{fingerprint}", Auth, Access::Permission("auth:manage")),
            route_entry(AuthUserList, Get, "/v1/auth/users", Auth, Access::Permission("auth:manage")),
            route_entry(AuthEnrollmentAck, Post, "/v1/auth/enrollments/{fingerprint}/ack", Auth, Public),
            route_entry(Logs, Get, "/v1/logs", Log, Access::MaintenanceOr("system:read")),
            route_entry(LogsFollow, Get, "/v1/logs/follow", Log, Access::MaintenanceOr("system:read")),
            route_entry(Security, Get, "/v1/security", SecurityService, Access::Permission("security:read")),
            route_entry(Services, Get, "/v1/services", ServiceState, Access::Permission("system:read")),
            route_entry(InstallPlan, Post, "/v1/install/plan", Provision, Access::MaintenanceOr("admin")),
            route_entry(Install, Post, "/v1/install", Provision, Access::MaintenanceOr("admin")),
            route_entry(UpdatePrepare, Post, "/v1/updates/prepare", Provision, Access::Permission("system:update")),
            route_entry(UpdateApply, Post, "/v1/updates/{update_id}/apply", Provision, Access::Permission("system:update")),
            route_entry(UpdateStatus, Get, "/v1/updates/{update_id}", Provision, Access::Permission("system:read")),
            route_entry(Disks, Get, "/v1/disks", Provision, Access::MaintenanceOr("system:read")),
            route_entry(DiskWipePreview, Post, "/v1/disk-wipes/preview", Provision, Access::MaintenanceOr("admin")),
            route_entry(DiskWipe, Post, "/v1/disk-wipes", Provision, Access::MaintenanceOr("admin")),
            route_entry(Config, Get, "/v1/config", Provision, Access::Permission("system:read")),
            route_entry(ConfigDefault, Get, "/v1/config/default", Provision, Access::MaintenanceOr("system:read")),
            route_entry(ConfigHistory, Get, "/v1/config/history", Provision, Access::Permission("system:read")),
            route_entry(ConfigSnapshot, Get, "/v1/config/snapshots/{update_id}", Provision, Access::Permission("system:read")),
            route_entry(RollbackHistory, Get, "/v1/rollback/history", Provision, Access::Permission("system:read")),
            route_entry(Reset, Post, "/v1/reset", Provision, Access::Permission("admin")),
            route_entry(PowerReboot, Post, "/v1/power/reboot", Provision, Access::MaintenanceOr("admin")),
            route_entry(PowerShutdown, Post, "/v1/power/shutdown", Provision, Access::Permission("admin")),
            route_entry(VmCreate, Post, "/v1/vms", Vm, Access::Permission("vm:create")),
            route_entry(VmStart, Post, "/v1/vms/{vm_id}/start", Vm, Access::Permission("vm:start")),
            route_entry(VmStop, Post, "/v1/vms/{vm_id}/stop", Vm, Access::Permission("vm:stop")),
            route_entry(VmDelete, Delete, "/v1/vms/{vm_id}", Vm, Access::Permission("vm:delete")),
            route_entry(VmGet, Get, "/v1/vms/{vm_id}", Vm, Access::Permission("vm:read")),
            route_entry(VmList, Get, "/v1/vms", Vm, Access::Permission("vm:read")),
            route_entry(VmUpload, Put, "/v1/vms/{vm_id}/files", Vm, Access::Permission("vm:upload")),
            route_entry(VmSerialLog, Get, "/v1/vms/{vm_id}/serial-log", Vm, Access::Permission("vm:read")),
            route_entry(ReconcileCatalog, Get, "/apis", Reconcile, Access::Permission("system:read")),
            route_entry(ReconcileApply, Post, "/apply", Reconcile, Access::Permission("system:update")),
            route_entry(ReconcileList, Get, "/apis/{group}/{version}/{collection}", Reconcile, Access::Permission("system:read")),
            route_entry(ReconcileGet, Get, "/apis/{group}/{version}/{collection}/{name}", Reconcile, Access::Permission("system:read")),
            route_entry(ReconcileDelete, Delete, "/apis/{group}/{version}/{collection}/{name}", Reconcile, Access::Permission("system:update")),
            route_entry(ReconcileStatus, Put, "/apis/{group}/{version}/{collection}/{name}/status", Reconcile, Access::Permission("system:update")),
            route_entry(ReconcileFinalizers, Put, "/apis/{group}/{version}/{collection}/{name}/finalizers", Reconcile, Access::Permission("system:update")),
        ]
    }

    fn concrete_path(pattern: &str) -> (String, Option<&str>) {
        let placeholder = pattern.split('/').find_map(super::placeholder);
        let path = pattern
            .split('/')
            .map(|segment| match super::placeholder(segment) {
                Some(_) => "sample-value".to_owned(),
                None => segment.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("/");
        (path, placeholder)
    }

    fn assert_family(lookup: Lookup<'_>, path: &str, expected_service: Service) {
        let route = match lookup {
            Lookup::Found { route, .. } => route,
            other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                panic!("expected Found for {path}, got {other:?}")
            }
        };
        assert_eq!(route.service, expected_service, "path {path}");
    }

    fn assert_reachable(route: &Route, path: &str, placeholder: Option<&str>) {
        let Lookup::Found {
            route: matched,
            params,
        } = super::resolve(route.method, path)
        else {
            panic!("expected Found for {} {path}", route.pattern);
        };
        assert_eq!(*matched, *route);
        assert_eq!(params.get("unknown"), None);
        match placeholder {
            Some(name) => assert_eq!(params.get(name), Some("sample-value")),
            None => assert_eq!(params.get("any"), None),
        }
    }

    #[test]
    fn route_table_has_exact_43_entries() {
        // ARRANGE
        let expected = expected_routes();

        // ACT
        let actual_len = ALL.len();
        let actual: Vec<Route> = ALL.to_vec();

        // ASSERT
        assert_eq!(actual_len, 43);
        assert_eq!(expected.len(), 43);
        assert_eq!(actual, expected);
    }

    #[test]
    fn route_table_pairs_are_unique() {
        // ARRANGE
        let routes = ALL;

        // ACT
        let has_duplicate = routes.iter().enumerate().any(|(index, route)| {
            routes
                .iter()
                .skip(index + 1)
                .any(|other| route.method == other.method && route.pattern == other.pattern)
        });

        // ASSERT
        assert!(
            !has_duplicate,
            "route table must not contain duplicate pairs"
        );
    }

    #[test]
    fn method_parse_accepts_only_concrete_uppercase_names() {
        // ARRANGE
        let accepted = [
            ("GET", Method::Get),
            ("POST", Method::Post),
            ("PUT", Method::Put),
            ("DELETE", Method::Delete),
        ];
        let rejected = ["get", "Post", "PATCH", "HEAD", "OPTIONS", "", " GET"];

        // ACT
        let parsed: Vec<Option<Method>> =
            accepted.iter().map(|pair| Method::parse(pair.0)).collect();
        let rejected_results: Vec<Option<Method>> =
            rejected.iter().map(|value| Method::parse(value)).collect();

        // ASSERT
        for ((_, expected), actual) in accepted.iter().copied().zip(parsed) {
            assert_eq!(actual, Some(expected));
        }
        assert!(rejected_results.iter().all(Option::is_none));
    }

    #[test]
    fn route_permissions_use_exact_eleven_permission_set() {
        // ARRANGE
        let mut used: Vec<&str> = ALL
            .iter()
            .filter_map(|route| match route.access {
                Access::Public => None,
                Access::Permission(permission) | Access::MaintenanceOr(permission) => {
                    Some(permission)
                }
            })
            .collect();
        used.sort_unstable();
        used.dedup();

        // ACT
        let all_non_empty = used.iter().all(|permission| !permission.is_empty());
        let process_read_unused = !used.contains(&"process:read");
        let all_parse_as_config_permission = used
            .iter()
            .all(|permission| permission.parse::<Permission>().is_ok());
        let config_parse = "process:read".parse::<Permission>();

        // ASSERT
        assert!(all_non_empty);
        assert_eq!(used, EXPECTED_PERMISSIONS);
        assert!(process_read_unused);
        assert!(all_parse_as_config_permission);
        assert_eq!(config_parse, Ok(Permission::ProcessRead));
    }

    #[test]
    fn public_routes_are_exactly_the_four_expected_endpoints() {
        // ARRANGE
        let actual: Vec<(Method, &str)> = ALL
            .iter()
            .filter(|route| route.access == Access::Public)
            .map(|route| (route.method, route.pattern))
            .collect();

        // ACT
        let actual_count = actual.len();
        let all_expected_present = EXPECTED_PUBLIC_ROUTES
            .iter()
            .all(|expected| actual.contains(expected));
        let no_extra = actual
            .iter()
            .all(|candidate| EXPECTED_PUBLIC_ROUTES.contains(candidate));

        // ASSERT
        assert_eq!(actual_count, 4);
        assert!(all_expected_present);
        assert!(no_extra);
    }

    #[test]
    fn process_route_is_absent_and_resolves_not_found() {
        // ARRANGE
        let absent_from_table = ALL.iter().all(|route| {
            route.pattern != "/v1/processes" && route.pattern != "/v1/processes/{process_id}"
        });

        // ACT
        let lookup = super::resolve(Method::Get, "/v1/processes");

        // ASSERT
        assert!(absent_from_table);
        assert_eq!(lookup, Lookup::NotFound);
    }

    #[test]
    fn every_route_is_reachable_by_matcher() {
        // ARRANGE
        let mut concrete_cases = Vec::new();
        for route in ALL {
            let (path, placeholder) = concrete_path(route.pattern);
            concrete_cases.push((*route, path, placeholder));
        }

        // ACT
        for (route, path, placeholder) in concrete_cases {
            // ASSERT
            assert_reachable(&route, &path, placeholder);
        }
    }

    #[test]
    fn matcher_covers_all_route_families() {
        // ARRANGE
        let cases = [
            (Method::Get, "/v1/version", Service::Version),
            (Method::Post, "/v1/auth/csrs", Service::Auth),
            (Method::Get, "/v1/logs", Service::Log),
            (Method::Get, "/v1/logs/follow", Service::Log),
            (Method::Get, "/v1/security", Service::Security),
            (Method::Get, "/v1/services", Service::ServiceState),
            (Method::Post, "/v1/install/plan", Service::Provision),
            (Method::Post, "/v1/install", Service::Provision),
            (Method::Post, "/v1/updates/prepare", Service::Provision),
            (Method::Get, "/v1/disks", Service::Provision),
            (Method::Post, "/v1/disk-wipes/preview", Service::Provision),
            (Method::Post, "/v1/disk-wipes", Service::Provision),
            (Method::Get, "/v1/config", Service::Provision),
            (Method::Get, "/v1/config/default", Service::Provision),
            (Method::Get, "/v1/config/history", Service::Provision),
            (Method::Get, "/v1/rollback/history", Service::Provision),
            (Method::Post, "/v1/reset", Service::Provision),
            (Method::Post, "/v1/power/reboot", Service::Provision),
            (Method::Post, "/v1/power/shutdown", Service::Provision),
            (Method::Post, "/v1/vms", Service::Vm),
            (Method::Get, "/v1/vms", Service::Vm),
            (Method::Get, "/apis", Service::Reconcile),
            (Method::Post, "/apply", Service::Reconcile),
            (
                Method::Get,
                "/apis/network.muak.dev/v1alpha1/links",
                Service::Reconcile,
            ),
        ];

        // ACT
        for (method, path, expected_service) in cases {
            // ASSERT
            assert_family(super::resolve(method, path), path, expected_service);
        }
    }

    #[test]
    fn unknown_paths_resolve_not_found() {
        // ARRANGE
        let unknown = [
            (Method::Get, "/"),
            (Method::Get, ""),
            (Method::Get, "/v2/version"),
            (Method::Get, "/v1/does-not-exist"),
            (Method::Put, "/v1/auth/csrs//approve"),
        ];

        // ACT
        let results: Vec<Lookup<'_>> = unknown
            .iter()
            .copied()
            .map(|(method, path)| super::resolve(method, path))
            .collect();

        // ASSERT
        assert!(
            results
                .iter()
                .all(|lookup| matches!(lookup, Lookup::NotFound))
        );
        assert_eq!(super::resolve(Method::Get, "/"), Lookup::NotFound);
        assert_eq!(super::resolve(Method::Get, ""), Lookup::NotFound);
        assert_eq!(super::resolve(Method::Get, "/v2/version"), Lookup::NotFound);
        assert_eq!(
            super::resolve(Method::Get, "/v1/does-not-exist"),
            Lookup::NotFound
        );
        assert_eq!(
            super::resolve(Method::Put, "/v1/auth/csrs//approve"),
            Lookup::NotFound
        );
    }

    #[test]
    fn known_path_with_wrong_method_returns_method_not_allowed() {
        // ARRANGE
        let cases = [
            (Method::Post, "/v1/version"),
            (Method::Get, "/v1/install"),
            (Method::Delete, "/v1/disks"),
            (Method::Put, "/v1/vms"),
            (Method::Delete, "/v1/config"),
            (Method::Get, "/v1/power/reboot"),
        ];

        // ACT
        for (method, path) in cases {
            let lookup = super::resolve(method, path);
            // ASSERT
            assert_eq!(lookup, Lookup::MethodNotAllowed, "path {path}");
        }
    }

    #[test]
    fn trailing_slashes_are_strict() {
        // ARRANGE
        let cases = [
            (Method::Get, "/v1/version/"),
            (Method::Post, "/v1/install/"),
            (Method::Get, "/v1/auth/csrs/"),
            (Method::Get, "/v1/vms/"),
            (Method::Post, "/v1/vms/abc/start/"),
        ];

        // ACT
        for (method, path) in cases {
            let lookup = super::resolve(method, path);
            // ASSERT
            assert_eq!(lookup, Lookup::NotFound, "path {path}");
        }
    }

    #[test]
    fn params_are_borrowed_raw_and_not_decoded() {
        // ARRANGE
        let csr_path = String::from("/v1/auth/csrs/aa%2Fbb");
        let vm_path = String::from("/v1/vms/vm%20one");
        let upload_path = String::from("/v1/vms/vm-1/files");
        let other_path = String::from("/v1/vms/vm-1/serial-log");

        // ACT
        let csr = super::resolve(Method::Get, &csr_path);
        let vm = super::resolve(Method::Get, &vm_path);
        let upload = super::resolve(Method::Put, &upload_path);
        let serial = super::resolve(Method::Get, &other_path);

        // ASSERT
        match csr {
            Lookup::Found { params, .. } => assert_eq!(params.get("fingerprint"), Some("aa%2Fbb")),
            other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                panic!("expected Found, got {other:?}")
            }
        }
        match vm {
            Lookup::Found { params, .. } => assert_eq!(params.get("vm_id"), Some("vm%20one")),
            other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                panic!("expected Found, got {other:?}")
            }
        }
        match upload {
            Lookup::Found { params, .. } => assert_eq!(params.get("vm_id"), Some("vm-1")),
            other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                panic!("expected Found, got {other:?}")
            }
        }
        match serial {
            Lookup::Found { params, .. } => assert_eq!(params.get("vm_id"), Some("vm-1")),
            other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                panic!("expected Found, got {other:?}")
            }
        }
    }

    #[test]
    fn matcher_extracts_multiple_placeholders_for_reconcile_routes() {
        // ARRANGE
        let path = "/apis/network.muak.dev/v1alpha1/links/link0";

        // ACT
        let lookup = super::resolve(Method::Get, path);

        // ASSERT
        match lookup {
            Lookup::Found { route, params } => {
                assert_eq!(route.endpoint, Endpoint::ReconcileGet);
                assert_eq!(params.get("group"), Some("network.muak.dev"));
                assert_eq!(params.get("version"), Some("v1alpha1"));
                assert_eq!(params.get("collection"), Some("links"));
                assert_eq!(params.get("name"), Some("link0"));
                assert_eq!(params.get("unknown"), None);
            }
            other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                panic!("expected Found, got {other:?}")
            }
        }
    }

    #[test]
    fn lookup_and_params_borrow_only_the_input_path() {
        // ARRANGE
        let owned_path = String::from("/v1/auth/csrs/borrowed");
        let borrowed: &str = owned_path.as_str();

        // ACT
        let value = match super::resolve(Method::Get, borrowed) {
            Lookup::Found { params, .. } => params.get("fingerprint"),
            Lookup::MethodNotAllowed | Lookup::NotFound => None,
        };

        // ASSERT
        assert_eq!(value, Some("borrowed"));
    }

    #[test]
    fn params_lifetime_is_not_tied_to_self() {
        // ARRANGE
        let path = String::from("/v1/vms/abc");

        // ACT
        let borrowed = match super::resolve(Method::Get, &path) {
            Lookup::Found { params, .. } => params.get("vm_id"),
            Lookup::MethodNotAllowed | Lookup::NotFound => None,
        };

        // ASSERT
        assert_eq!(borrowed, Some("abc"));
    }
}
