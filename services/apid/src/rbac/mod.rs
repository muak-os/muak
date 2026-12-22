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

use config::permission::Permission;
use error::RbacError;
#[cfg(test)]
use generated::{KNOWN_METHODS, MAINTENANCE_METHODS, UNAUTHENTICATED_METHODS};
pub(crate) use generated::{MethodRequirement, method_permission};
use user::Authenticated;

/// Checks if a request is authorized based on the path and client fingerprint.
///
/// # Errors
///
/// Returns an error if the method requires authentication and the client is
/// missing, revoked, unknown, or lacks the required permission.
pub fn check_access(path: &str, client_fingerprint: Option<&str>) -> Result<(), RbacError> {
    match method_permission(path) {
        MethodRequirement::Unauthenticated => Ok(()),
        MethodRequirement::Unknown => Err(RbacError::UnknownMethod),
        MethodRequirement::RequiresPermission(required)
        | MethodRequirement::MaintenanceOrPermission(required) => {
            let fingerprint = client_fingerprint.ok_or(RbacError::Unauthenticated)?;

            // `current` caches the parsed auth state and only re-reads it when the
            // file mtime changed, so reload and revocation stay prompt while the
            // hot path only pays one mtime check and a read lock.
            let auth = config::auth::current().map_err(|_config| RbacError::Internal)?;

            authorize(&auth, fingerprint, required)
        }
    }
}

// Authorizes a known fingerprint against the given auth state without copying it.
fn authorize(
    auth: &config::auth::State,
    fingerprint: &str,
    required: Permission,
) -> Result<(), RbacError> {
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
    use super::*;

    #[test]
    fn unauthenticated_methods_allowed() {
        // ASSERT
        check_access("/muak.auth.v1.AuthService/SubmitCsr", None).unwrap();
        check_access("/muak.auth.v1.AuthService/GetCsrStatus", None).unwrap();
        check_access("/muak.auth.v1.AuthService/AckEnrollment", None).unwrap();
    }

    #[test]
    fn maintenance_methods_require_auth_outside_maintenance() {
        // ASSERT
        assert!(matches!(
            check_access("/muak.provision.v1.ProvisionService/Install", None),
            Err(RbacError::Unauthenticated)
        ));
        assert!(matches!(
            check_access("/muak.provision.v1.ProvisionService/ListDisks", None),
            Err(RbacError::Unauthenticated)
        ));
        assert!(matches!(
            check_access("/muak.log.v1.LogService/GetLogs", None),
            Err(RbacError::Unauthenticated)
        ));
        assert!(matches!(
            check_access("/muak.log.v1.LogService/FollowLogs", None),
            Err(RbacError::Unauthenticated)
        ));
    }

    #[test]
    fn maintenance_methods_are_maintenance_or_permission() {
        // ASSERT
        for path in MAINTENANCE_METHODS {
            assert!(
                matches!(
                    method_permission(path),
                    MethodRequirement::MaintenanceOrPermission(_)
                ),
                "Expected MaintenanceOrPermission for {path}",
            );
        }
    }

    #[test]
    fn service_state_service_requires_system_read() {
        // ARRANGE
        let path = "/muak.service.v1.ServiceStateService/ListServiceStates";

        // ACT
        let requirement = method_permission(path);

        // ASSERT
        assert_eq!(
            requirement,
            MethodRequirement::RequiresPermission(Permission::SystemRead)
        );
        assert!(matches!(
            check_access(path, None),
            Err(RbacError::Unauthenticated)
        ));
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
        let path = "/muak.vm.v1.VmService/CreateVm";

        // ACT
        let result = check_access(path, None);

        // ASSERT
        assert!(matches!(result, Err(RbacError::Unauthenticated)));
    }

    #[test]
    fn known_methods_not_empty() {
        // ARRANGE
        let count = KNOWN_METHODS.len();

        // ASSERT
        assert_ne!(
            KNOWN_METHODS,
            Vec::<&str>::new(),
            "KNOWN_METHODS must list every permitted RPC"
        );
        assert!(count > 0);
    }

    #[test]
    fn unauthenticated_methods_list() {
        // ASSERT
        assert!(UNAUTHENTICATED_METHODS.contains(&"/muak.auth.v1.AuthService/SubmitCsr"));
        assert!(UNAUTHENTICATED_METHODS.contains(&"/muak.auth.v1.AuthService/GetCsrStatus"));
        assert!(UNAUTHENTICATED_METHODS.contains(&"/muak.auth.v1.AuthService/AckEnrollment"));
        assert!(UNAUTHENTICATED_METHODS.contains(&"/muak.version.v1.VersionService/GetVersion"));
        assert_eq!(UNAUTHENTICATED_METHODS.len(), 4);
    }

    #[test]
    fn maintenance_methods_list() {
        // ASSERT
        assert!(MAINTENANCE_METHODS.contains(&"/muak.provision.v1.ProvisionService/Install"));
        assert!(MAINTENANCE_METHODS.contains(&"/muak.provision.v1.ProvisionService/ListDisks"));
        assert!(
            MAINTENANCE_METHODS.contains(&"/muak.provision.v1.ProvisionService/GetDefaultConfig")
        );
        assert!(MAINTENANCE_METHODS.contains(&"/muak.provision.v1.ProvisionService/Reboot"));
        assert!(MAINTENANCE_METHODS.contains(&"/muak.provision.v1.ProvisionService/PlanInstall"));
        assert!(MAINTENANCE_METHODS.contains(&"/muak.provision.v1.ProvisionService/WipeDisk"));
        assert!(MAINTENANCE_METHODS.contains(&"/muak.log.v1.LogService/GetLogs"));
        assert!(MAINTENANCE_METHODS.contains(&"/muak.log.v1.LogService/FollowLogs"));
        assert_ne!(MAINTENANCE_METHODS, Vec::<&str>::new());
        for method in MAINTENANCE_METHODS {
            assert!(
                KNOWN_METHODS.contains(method),
                "Maintenance method {method} is not a known method",
            );
        }
    }

    fn state(users: &[(&str, &[Permission])], revoked: &[&str]) -> config::auth::State {
        config::auth::State {
            users: users
                .iter()
                .map(|&(fingerprint, permissions)| config::auth::User {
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
        // ASSERT
        for method in UNAUTHENTICATED_METHODS {
            assert!(
                !MAINTENANCE_METHODS.contains(method),
                "Method {method} should not be in both unauthenticated and maintenance lists",
            );
        }
    }
}
