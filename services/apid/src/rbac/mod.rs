//! Role-Based Access Control (RBAC) for the API gateway.

pub mod error;
mod user;

use api::error::ApiError;
use api::route::Access;
use config::auth::State;
use config::permission::Permission;
use error::RbacError;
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
    use api::route;
    use api::route::{ALL, Lookup, Method, Route, Service};
    use config::auth::User;

    use super::*;
    use crate::constants::{
        Backend, GRANOLA_SOCKET, PROVISIOND_SOCKET, RECONCILED_SOCKET, WORKLOADD_SOCKET,
    };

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
    fn authenticated_without_cert_denied() {
        // ARRANGE
        let requirement = requirement(Access::Permission("vm:create")).expect("requirement");

        // ACT
        let result = enforce_with_state(requirement, None, false, None);

        // ASSERT
        assert!(matches!(result, Err(RbacError::Unauthenticated)));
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
    fn process_route_is_absent_and_resolves_not_found() {
        // ARRANGE & ACT
        let process = route::resolve(Method::Get, "/v1/processes");
        let absent = ALL.iter().all(|route| route.pattern != "/v1/processes");

        // ASSERT
        assert_eq!(process, Lookup::NotFound);
        assert!(absent);
    }

    const fn method_text(method: Method) -> &'static str {
        match method {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
        }
    }

    fn concrete_segment(segment: &str) -> &str {
        if route::placeholder(segment).is_some() {
            "sample"
        } else {
            segment
        }
    }

    fn concrete_path(pattern: &str) -> String {
        pattern
            .split('/')
            .map(concrete_segment)
            .collect::<Vec<_>>()
            .join("/")
    }

    fn record_route(
        route: &'static Route,
        seen: &mut Vec<(Method, &str)>,
        failures: &mut Vec<String>,
    ) {
        let key = (route.method, route.pattern);
        if seen.contains(&key) {
            failures.push(format!("duplicate route {key:?}"));
        } else {
            seen.push(key);
        }
        if Method::parse(method_text(route.method)) != Some(route.method) {
            failures.push(format!("method parse failed for {key:?}"));
        }
        let path = concrete_path(route.pattern);

        match route::resolve(route.method, &path) {
            Lookup::Found { route: found, .. } if found == route => {}
            Lookup::Found { route: found, .. } => {
                failures.push(format!("found wrong route for {key:?}: {found:?}"));
            }
            Lookup::MethodNotAllowed => {
                failures.push(format!("method not allowed for {key:?}"));
            }
            Lookup::NotFound => failures.push(format!("not found for {key:?}")),
        }
    }

    #[test]
    fn route_table_has_43_unique_routes_and_every_route_matches() {
        // ARRANGE
        let mut seen: Vec<(Method, &str)> = Vec::new();
        let mut failures: Vec<String> = Vec::new();

        // ACT
        for route in ALL {
            record_route(route, &mut seen, &mut failures);
        }

        // ASSERT
        assert_eq!(ALL.len(), 43);
        assert_eq!(seen.len(), 43);
        assert!(failures.is_empty(), "route matcher failures: {failures:?}");
    }

    #[test]
    fn unknown_paths_and_method_mismatches_resolve_as_expected() {
        // ARRANGE & ACT
        let unknown = route::resolve(Method::Get, "/v1/does-not-exist");
        let wrong_method = route::resolve(Method::Post, "/v1/version");
        let unsupported = Method::parse("PATCH");
        let process_wrong_method = route::resolve(Method::Post, "/v1/processes");

        // ASSERT
        assert_eq!(unknown, Lookup::NotFound);
        assert_eq!(wrong_method, Lookup::MethodNotAllowed);
        assert_eq!(unsupported, None);
        assert_eq!(process_wrong_method, Lookup::NotFound);
    }

    const fn expected_socket(service: Service) -> &'static str {
        match service {
            Service::Auth | Service::Provision | Service::Security | Service::Version => {
                PROVISIOND_SOCKET
            }
            Service::Log | Service::ServiceState => GRANOLA_SOCKET,
            Service::Vm => WORKLOADD_SOCKET,
            Service::Reconcile => RECONCILED_SOCKET,
        }
    }

    #[test]
    fn backend_slot_mapping_matches_route_services() {
        // ARRANGE
        let expected: Vec<&str> = ALL
            .iter()
            .map(|route| expected_socket(route.service))
            .collect();

        // ACT
        let actual: Vec<&str> = ALL
            .iter()
            .map(|route| Backend::for_service(route.service).default_socket())
            .collect();

        // ASSERT
        assert_eq!(actual, expected);
    }

    #[test]
    fn reconcile_routes_require_system_read_and_update() {
        // ARRANGE
        let reads = [
            (Method::Get, "/apis"),
            (Method::Get, "/apis/network.muak.dev/v1alpha1/links"),
            (Method::Get, "/apis/network.muak.dev/v1alpha1/links/link0"),
        ];
        let writes = [
            (Method::Post, "/apply"),
            (
                Method::Delete,
                "/apis/network.muak.dev/v1alpha1/links/link0",
            ),
            (
                Method::Put,
                "/apis/network.muak.dev/v1alpha1/links/link0/status",
            ),
            (
                Method::Put,
                "/apis/network.muak.dev/v1alpha1/links/link0/finalizers",
            ),
        ];

        // ACT
        let read_results: Vec<Requirement> = reads
            .iter()
            .map(|&(method, path)| match route::resolve(method, path) {
                Lookup::Found { route, .. } => {
                    assert_eq!(route.service, Service::Reconcile);

                    requirement(route.access).unwrap()
                }
                other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                    panic!("expected reconcile route for {path}, got {other:?}")
                }
            })
            .collect();
        let write_results: Vec<Requirement> = writes
            .iter()
            .map(|&(method, path)| match route::resolve(method, path) {
                Lookup::Found { route, .. } => {
                    assert_eq!(route.service, Service::Reconcile);

                    requirement(route.access).unwrap()
                }
                other @ (Lookup::MethodNotAllowed | Lookup::NotFound) => {
                    panic!("expected reconcile route for {path}, got {other:?}")
                }
            })
            .collect();

        // ASSERT
        assert!(
            read_results
                .iter()
                .all(|req| *req == Requirement::Permission(Permission::SystemRead))
        );
        assert!(
            write_results
                .iter()
                .all(|req| *req == Requirement::Permission(Permission::SystemUpdate))
        );
    }

    #[test]
    fn requirement_enforces_public_maintenance_and_certificate_rules() {
        // ARRANGE
        let public = requirement(Access::Public).unwrap();
        let maintenance = requirement(Access::MaintenanceOr("system:read")).unwrap();
        let permission = requirement(Access::Permission("system:read")).unwrap();

        // ACT
        let public_result = enforce_with_state(public, None, false, None);
        let maintenance_allowed = enforce_with_state(maintenance, None, true, None);
        let maintenance_denied = enforce_with_state(maintenance, None, false, None);
        let permission_denied = enforce_with_state(permission, None, true, None);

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
}
