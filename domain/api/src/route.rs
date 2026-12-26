//! Static route table, access metadata, and transport-neutral path matcher.

use Access::{MaintenanceOr, Permission, Public};
use Method::{Delete, Get, Post, Put};
use Service::{Auth, Log, Provision, Security, ServiceState, Version, Vm};

/// Complete static route table for API version `/v1`.
#[rustfmt::skip]
pub const ALL: &[Route] = &[
    route(Get, "/v1/version", Version, Public),
    route(Post, "/v1/auth/csrs", Auth, Public),
    route(Get, "/v1/auth/csrs/{fingerprint}", Auth, Public),
    route(Get, "/v1/auth/csrs", Auth, Permission("auth:manage")),
    route(Post, "/v1/auth/csrs/{fingerprint}/approve", Auth, Permission("auth:manage")),
    route(Delete, "/v1/auth/users/{fingerprint}", Auth, Permission("auth:manage")),
    route(Get, "/v1/auth/users", Auth, Permission("auth:manage")),
    route(Post, "/v1/auth/enrollments/{fingerprint}/ack", Auth, Public),
    route(Get, "/v1/logs", Log, MaintenanceOr("system:read")),
    route(Get, "/v1/logs/follow", Log, MaintenanceOr("system:read")),
    route(Get, "/v1/security", Security, Permission("security:read")),
    route(Get, "/v1/services", ServiceState, Permission("system:read")),
    route(Post, "/v1/install/plan", Provision, MaintenanceOr("admin")),
    route(Post, "/v1/install", Provision, MaintenanceOr("admin")),
    route(Post, "/v1/updates/prepare", Provision, Permission("system:update")),
    route(Post, "/v1/updates/{update_id}/apply", Provision, Permission("system:update")),
    route(Get, "/v1/updates/{update_id}", Provision, Permission("system:read")),
    route(Get, "/v1/disks", Provision, MaintenanceOr("system:read")),
    route(Post, "/v1/disk-wipes/preview", Provision, MaintenanceOr("admin")),
    route(Post, "/v1/disk-wipes", Provision, MaintenanceOr("admin")),
    route(Get, "/v1/config", Provision, Permission("system:read")),
    route(Get, "/v1/config/default", Provision, MaintenanceOr("system:read")),
    route(Get, "/v1/config/history", Provision, Permission("system:read")),
    route(Get, "/v1/config/snapshots/{update_id}", Provision, Permission("system:read")),
    route(Get, "/v1/rollback/history", Provision, Permission("system:read")),
    route(Post, "/v1/reset", Provision, Permission("admin")),
    route(Post, "/v1/power/reboot", Provision, MaintenanceOr("admin")),
    route(Post, "/v1/power/shutdown", Provision, Permission("admin")),
    route(Post, "/v1/vms", Vm, Permission("vm:create")),
    route(Post, "/v1/vms/{vm_id}/start", Vm, Permission("vm:start")),
    route(Post, "/v1/vms/{vm_id}/stop", Vm, Permission("vm:stop")),
    route(Delete, "/v1/vms/{vm_id}", Vm, Permission("vm:delete")),
    route(Get, "/v1/vms/{vm_id}", Vm, Permission("vm:read")),
    route(Get, "/v1/vms", Vm, Permission("vm:read")),
    route(Put, "/v1/vms/{vm_id}/files", Vm, Permission("vm:upload")),
    route(Get, "/v1/vms/{vm_id}/serial-log", Vm, Permission("vm:read")),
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

/// Raw percent-encoded path parameters borrowed from the request path.
/// Raw percent-encoded path parameters borrowed from the request path.
///
/// The frozen route table defines at most one placeholder per route, so a
/// resolved request currently carries at most one parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params<'a> {
    name: Option<&'static str>,
    value: &'a str,
}

impl<'a> Params<'a> {
    /// Returns the raw path segment for the named placeholder.
    #[must_use = "callers must handle whether the named parameter exists"]
    pub fn get(&self, name: &str) -> Option<&'a str> {
        (self.name == Some(name)).then_some(self.value)
    }
}

/// Resolves a method and path against the static route table.
///
/// Returned parameters borrow only `path` and are not percent-decoded.
#[must_use = "callers must handle the route lookup result"]
pub fn resolve(method: Method, path: &str) -> Lookup<'_> {
    for route in ALL {
        if route.method == method
            && let Some(params) = match_pattern(route.pattern, path)
        {
            return Lookup::Found { route, params };
        }
    }
    if ALL
        .iter()
        .any(|route| match_pattern(route.pattern, path).is_some())
    {
        Lookup::MethodNotAllowed
    } else {
        Lookup::NotFound
    }
}

const fn route(method: Method, pattern: &'static str, service: Service, access: Access) -> Route {
    Route {
        method,
        pattern,
        service,
        access,
    }
}

fn match_pattern<'a>(pattern: &'static str, path: &'a str) -> Option<Params<'a>> {
    let mut pattern_segments = pattern.split('/');
    let mut path_segments = path.split('/');
    let mut params = Params {
        name: None,
        value: "",
    };
    loop {
        let (pattern_segment, path_segment) = match (pattern_segments.next(), path_segments.next())
        {
            (None, None) => return Some(params),
            (Some(pattern_segment), Some(path_segment)) => (pattern_segment, path_segment),
            _ => return None,
        };
        if let Some(name) = placeholder_name(pattern_segment) {
            params = Params {
                name: Some(name),
                value: non_empty(path_segment)?,
            };
            continue;
        }
        if pattern_segment != path_segment {
            return None;
        }
    }
}

fn placeholder_name(segment: &'static str) -> Option<&'static str> {
    let rest = segment.strip_prefix('{')?;
    rest.strip_suffix('}')
}

fn non_empty(segment: &str) -> Option<&str> {
    (!segment.is_empty()).then_some(segment)
}
