//! Role-Based Access Control (RBAC) for the API gateway.

pub mod error;
mod user;

// Include the generated RBAC rules from build.rs
#[expect(
    clippy::inline_modules,
    unreachable_pub,
    reason = "generated RBAC rules"
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/rbac_rules.rs"));
}

use api::error::ApiError;
use api::route::Access;
use config::auth::State;
use config::permission::Permission;
use error::RbacError;
pub(crate) use generated::MethodRequirement;
#[cfg(test)]
use generated::{KNOWN_METHODS, MAINTENANCE_METHODS, UNAUTHENTICATED_METHODS};
use user::Authenticated;

/// Access requirement derived from a static API route entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Requirement {
    /// Route is available without authentication.
    Public,
    /// Route always requires a certificate with the permission.
    Permission(Permission),
    /// Route allows unauthenticated access only in maintenance mode.
    MaintenanceOr(Permission),
}

/// Checks if a legacy gRPC method is authorized for the client fingerprint.
///
/// # Errors
///
/// Returns an error if the method is unknown or requires authentication and
/// the client is missing, revoked, unknown, or lacks the required permission.
pub fn check_access(path: &str, client_fingerprint: Option<&str>) -> Result<(), RbacError> {
    enforce(requirement_for_method(path)?, client_fingerprint, false)
}

/// Checks if a legacy gRPC method is authorized using an injected auth state.
pub(crate) fn check_access_with_state(
    path: &str,
    client_fingerprint: Option<&str>,
    auth: Option<&State>,
) -> Result<(), RbacError> {
    enforce_with_state(
        requirement_for_method(path)?,
        client_fingerprint,
        false,
        auth,
    )
}

const fn requirement_for_method(path: &str) -> Result<Requirement, RbacError> {
    match method_permission(path) {
        MethodRequirement::Unknown => Err(RbacError::UnknownMethod),
    }
}

/// Returns the permission requirement for a gRPC method path.
#[must_use = "callers must branch on the required permission"]
pub(crate) const fn method_permission(path: &str) -> MethodRequirement {
    generated::method_permission(path)
}

/// Maps a static route access rule to a validated RBAC requirement.
///
/// # Errors
///
/// Returns an internal error when the route table contains an unknown
/// permission string.
pub(crate) fn requirement(access: Access) -> Result<Requirement, ApiError> {
    let parse = |text: &str| {
        text.parse::<Permission>()
            .map_err(|_error| ApiError::internal("unknown permission in route table"))
    };

    match access {
        Access::Public => Ok(Requirement::Public),
        Access::Permission(text) => parse(text).map(Requirement::Permission),
        Access::MaintenanceOr(text) => parse(text).map(Requirement::MaintenanceOr),
    }
}

/// Enforces a requirement for a request fingerprint and server mode.
///
/// # Errors
///
/// Returns an error when a protected route lacks a valid authorized client
/// certificate or when the auth state cannot be loaded.
pub(crate) fn enforce(
    requirement: Requirement,
    client_fingerprint: Option<&str>,
    maintenance_mode: bool,
) -> Result<(), RbacError> {
    enforce_with_state(requirement, client_fingerprint, maintenance_mode, None)
}

/// Enforces a requirement against an injected auth state or the configured
/// auth state when none is provided.
///
/// # Errors
///
/// Returns an error when a protected route lacks a valid authorized client
/// certificate or when the auth state cannot be loaded.
pub(crate) fn enforce_with_state(
    requirement: Requirement,
    client_fingerprint: Option<&str>,
    maintenance_mode: bool,
    auth: Option<&State>,
) -> Result<(), RbacError> {
    match requirement {
        Requirement::Public => Ok(()),
        Requirement::MaintenanceOr(_) if maintenance_mode => Ok(()),
        Requirement::Permission(required) | Requirement::MaintenanceOr(required) => {
            authorize_credentials(client_fingerprint, required, auth)
        }
    }
}

fn authorize_credentials(
    client_fingerprint: Option<&str>,
    required: Permission,
    auth: Option<&State>,
) -> Result<(), RbacError> {
    let fingerprint = client_fingerprint.ok_or(RbacError::Unauthenticated)?;

    if let Some(auth) = auth {
        authorize(auth, fingerprint, required)
    } else {
        let auth = config::auth::current().map_err(|_config| RbacError::Internal)?;

        authorize(&auth, fingerprint, required)
    }
}

fn authorize(auth: &State, fingerprint: &str, required: Permission) -> Result<(), RbacError> {
    if auth
        .revoked
        .iter()
        .any(|revoked| revoked.as_str() == fingerprint)
    {
        return Err(RbacError::CertificateRevoked);
    }

    let auth_user = auth
        .users
        .iter()
        .find(|user| user.fingerprint == fingerprint)
        .ok_or(RbacError::UnknownCertificate)?;

    if !Authenticated::from(auth_user).has_permission(required) {
        return Err(RbacError::PermissionDenied { required });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use api::route::{ALL, Lookup, Method, Route, Service};
    use config::auth::User;

    use super::*;
    use crate::constants::{GRANOLA_SOCKET, PROVISIOND_SOCKET, WORKLOADD_SOCKET};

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

    #[test]
    fn no_legacy_grpc_methods_are_generated() {
        // ARRANGE
        let legacy_paths = [
            "/muak.vm.v1.VmService/CreateVm",
            "/muak.vm.v1.VmService/UploadFile",
        ];

        // ACT
        let unauthenticated = UNAUTHENTICATED_METHODS;
        let maintenance = MAINTENANCE_METHODS;
        let known = KNOWN_METHODS;
        let legacy = legacy_paths.map(method_permission);

        // ASSERT
        assert_eq!(unauthenticated, Vec::<&str>::new());
        assert_eq!(maintenance, Vec::<&str>::new());
        assert_eq!(known, Vec::<&str>::new());
        assert!(
            legacy
                .into_iter()
                .all(|requirement| requirement == MethodRequirement::Unknown)
        );
    }

    #[test]
    fn removed_legacy_services_are_unknown() {
        // ARRANGE
        let paths = [
            "/muak.vm.v1.VmService/CreateVm",
            "/muak.provision.v1.ProvisionService/Install",
            "/muak.auth.v1.AuthService/SubmitCsr",
            "/muak.security.v1.SecurityService/GetSecurityState",
            "/muak.version.v1.VersionService/GetVersion",
            "/muak.log.v1.LogService/GetLogs",
        ];

        // ACT
        let requirements = paths.map(method_permission);

        // ASSERT
        for (path, requirement) in paths.iter().zip(requirements) {
            assert_eq!(requirement, MethodRequirement::Unknown, "{path}");
        }
    }

    #[test]
    fn unknown_method_denied() {
        // ARRANGE
        let path = "/muak.vm.v1.VmService/UnknownMethod";
        let fingerprint = "fp";

        // ACT
        let result = check_access(path, Some(fingerprint));

        // ASSERT
        assert!(matches!(result, Err(RbacError::UnknownMethod)));
    }

    #[test]
    fn unknown_service_denied() {
        // ARRANGE
        let path = "/unknown.Service/Method";
        let fingerprint = "fp";

        // ACT
        let result = check_access(path, Some(fingerprint));

        // ASSERT
        assert!(matches!(result, Err(RbacError::UnknownMethod)));
    }

    #[test]
    fn authenticated_without_cert_denied() {
        // ARRANGE
        let requirement = requirement(Access::Permission("vm:create")).expect("requirement");

        // ACT
        let result = enforce(requirement, None, false);

        // ASSERT
        assert!(matches!(result, Err(RbacError::Unauthenticated)));
    }

    #[test]
    fn known_methods_are_empty_after_vm_proto_removal() {
        // ARRANGE
        let count = KNOWN_METHODS.len();

        // ACT
        let known = KNOWN_METHODS;

        // ASSERT
        assert_eq!(count, 0);
        assert_eq!(known, Vec::<&str>::new());
    }

    #[test]
    fn unauthenticated_and_maintenance_lists_are_empty() {
        // ARRANGE
        let unauthenticated = UNAUTHENTICATED_METHODS;
        let maintenance = MAINTENANCE_METHODS;

        // ACT
        let lists_empty = (unauthenticated.is_empty(), maintenance.is_empty());

        // ASSERT
        assert_eq!(lists_empty, (true, true));
    }

    fn access_permission(access: Access) -> Option<&'static str> {
        match access {
            Access::Public => None,
            Access::Permission(text) | Access::MaintenanceOr(text) => Some(text),
        }
    }

    fn check_route_permission(route: &Route, used: &mut Vec<&'static str>) -> bool {
        let access = route.access;
        if access == Access::Public {
            return requirement(access) == Ok(Requirement::Public);
        }
        let Some(text) = access_permission(access) else {
            return false;
        };
        used.push(text);

        match requirement(access) {
            Ok(Requirement::Permission(permission) | Requirement::MaintenanceOr(permission)) => {
                text.parse::<Permission>() == Ok(permission)
            }
            Ok(Requirement::Public) | Err(_) => false,
        }
    }

    #[test]
    fn route_permissions_parse_to_config_permission() {
        // ARRANGE
        let mut used = Vec::new();

        // ACT
        let all_parsed = ALL
            .iter()
            .all(|route| check_route_permission(route, &mut used));

        // ASSERT
        assert!(all_parsed);
        assert_eq!(used.len(), ALL.len() - 4);
        for text in EXPECTED_PERMISSIONS {
            assert!(used.contains(&text), "missing permission {text}");
            text.parse::<Permission>()
                .expect("route permission must parse");
        }
        assert!(!used.contains(&"process:read"));
        assert_eq!(
            "process:read".parse::<Permission>(),
            Ok(Permission::ProcessRead)
        );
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
        let all_expected = EXPECTED_PUBLIC_ROUTES
            .iter()
            .all(|expected| actual.contains(expected));
        let no_extra = actual
            .iter()
            .all(|candidate| EXPECTED_PUBLIC_ROUTES.contains(candidate));

        // ASSERT
        assert_eq!(actual.len(), 4);
        assert!(all_expected);
        assert!(no_extra);
    }

    #[test]
    fn process_and_unmigrated_routes_resolve_as_expected() {
        // ARRANGE

        // ACT
        let process = api::route::resolve(Method::Get, "/v1/processes");
        let absent = ALL.iter().all(|route| route.pattern != "/v1/processes");
        let log = api::route::resolve(Method::Get, "/v1/logs");
        let services = api::route::resolve(Method::Get, "/v1/services");

        // ASSERT
        assert_eq!(process, Lookup::NotFound);
        assert!(absent);
        assert!(matches!(
            log,
            Lookup::Found { route, .. } if route.service == Service::Log
        ));
        assert!(matches!(
            services,
            Lookup::Found { route, .. } if route.service == Service::ServiceState
        ));
    }

    const fn expected_socket(service: Service) -> &'static str {
        match service {
            Service::Auth | Service::Provision | Service::Security | Service::Version => {
                PROVISIOND_SOCKET
            }
            Service::Log | Service::ServiceState => GRANOLA_SOCKET,
            Service::Vm => WORKLOADD_SOCKET,
        }
    }

    #[test]
    fn backend_socket_mapping_matches_route_services() {
        // ARRANGE
        let expected: Vec<&str> = ALL
            .iter()
            .map(|route| expected_socket(route.service))
            .collect();

        // ACT
        let actual: Vec<&str> = ALL
            .iter()
            .map(|route| crate::constants::backend_socket(route.service))
            .collect();

        // ASSERT
        assert_eq!(actual, expected);
    }

    #[test]
    fn requirement_enforces_public_maintenance_and_certificate_rules() {
        // ARRANGE
        let public = requirement(Access::Public).unwrap();
        let maintenance = requirement(Access::MaintenanceOr("system:read")).unwrap();
        let permission = requirement(Access::Permission("system:read")).unwrap();

        // ACT
        let public_result = enforce(public, None, false);
        let maintenance_allowed = enforce(maintenance, None, true);
        let maintenance_denied = enforce(maintenance, None, false);
        let permission_denied = enforce(permission, None, true);

        // ASSERT
        public_result.unwrap();
        maintenance_allowed.unwrap();
        assert!(matches!(
            maintenance_denied,
            Err(RbacError::Unauthenticated)
        ));
        assert!(matches!(permission_denied, Err(RbacError::Unauthenticated)));
    }

    #[test]
    fn invalid_route_permission_is_internal_error() {
        // ARRANGE
        let access = Access::Permission("not:a:permission");

        // ACT
        let result = requirement(access);

        // ASSERT
        assert_eq!(result.err().map(|error| error.code()), Some(Code::Internal));
    }

    fn state(users: &[(&str, &[Permission])], revoked: &[&str]) -> State {
        State {
            users: users
                .iter()
                .map(|&(fingerprint, permissions)| User {
                    fingerprint: fingerprint.to_owned(),
                    permissions: permissions.to_vec(),
                })
                .collect(),
            revoked: revoked.iter().map(|fp| (*fp).to_owned()).collect(),
        }
    }

    #[test]
    fn authorize_allows_granted_permission() {
        // ARRANGE
        let auth = state(&[("fp", &[Permission::VmRead])], &[]);

        // ACT
        let result = authorize(&auth, "fp", Permission::VmRead);

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn authorize_denies_missing_permission() {
        // ARRANGE
        let auth = state(&[("fp", &[Permission::VmRead])], &[]);

        // ACT
        let result = authorize(&auth, "fp", Permission::VmDelete);

        // ASSERT
        assert!(matches!(
            result,
            Err(RbacError::PermissionDenied {
                required: Permission::VmDelete
            })
        ));
    }

    #[test]
    fn authorize_allows_admin_for_any_permission() {
        // ARRANGE
        let auth = state(&[("fp", &[Permission::Admin])], &[]);

        // ACT
        let result = authorize(&auth, "fp", Permission::VmDelete);

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn authorize_denies_revoked_fingerprint() {
        // ARRANGE
        let auth = state(&[("fp", &[Permission::Admin])], &["other", "fp"]);

        // ACT
        let result = authorize(&auth, "fp", Permission::VmRead);

        // ASSERT
        assert!(matches!(result, Err(RbacError::CertificateRevoked)));
    }

    #[test]
    fn authorize_denies_unknown_fingerprint() {
        // ARRANGE
        let auth = state(&[("fp", &[Permission::Admin])], &[]);

        // ACT
        let result = authorize(&auth, "unknown", Permission::VmRead);

        // ASSERT
        assert!(matches!(result, Err(RbacError::UnknownCertificate)));
    }

    #[test]
    fn no_overlap_between_unauthenticated_and_maintenance() {
        // ARRANGE
        let unauthenticated = UNAUTHENTICATED_METHODS;
        let maintenance = MAINTENANCE_METHODS;

        // ACT
        let conflict = unauthenticated
            .iter()
            .find(|method| maintenance.contains(method));

        // ASSERT
        assert!(
            conflict.is_none(),
            "unauthenticated and maintenance lists must not overlap",
        );
    }
}
