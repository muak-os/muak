//! HTTP handler listing the authorized users.

use api::auth::{User, Users};
use api::error::ApiError;
use api_http::body::Body;
use config::auth::State;
use hyper::{Response, StatusCode};

use crate::enrollment;

pub(crate) fn list(installed: bool) -> Result<Response<Body>, ApiError> {
    if !installed {
        return Err(super::super::not_installed());
    }

    let auth = match enrollment::users::state() {
        Ok(Some(auth)) => auth,
        Ok(None) => {
            return Err(ApiError::internal(
                "Auth config is not initialized after installation",
            ));
        }
        Err(error) => return Err(ApiError::internal(error.to_string())),
    };

    api_http::json::response(StatusCode::OK, &users_from(&auth))
}

fn users_from(auth: &State) -> Users {
    let users = auth
        .users
        .iter()
        .map(|user| User {
            fingerprint: user.fingerprint.clone(),
            permissions: config::permission::collapse(&user.permissions),
        })
        .collect();

    Users {
        users,
        revoked_fingerprints: auth.revoked.clone(),
    }
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use config::auth::User as ConfigUser;
    use config::permission::Permission;

    use super::*;

    #[test]
    fn not_installed_is_typed() {
        // ARRANGE
        // No setup required.

        // ACT
        let error = crate::ipc::not_installed();

        // ASSERT
        assert_eq!(error.code(), Code::NotInstalled);
        assert!(error.message().contains("not been installed"));
    }

    #[test]
    fn users_collapse_permissions_and_keep_revoked() {
        // ARRANGE
        let auth = State {
            users: vec![ConfigUser {
                fingerprint: "aa".to_owned(),
                permissions: vec![Permission::SystemRead, Permission::SystemUpdate],
            }],
            revoked: vec!["bb".to_owned()],
        };

        // ACT
        let users = users_from(&auth);

        // ASSERT
        assert_eq!(
            users.users,
            [User {
                fingerprint: "aa".to_owned(),
                permissions: vec!["system:*".to_owned()],
            }]
        );
        assert_eq!(users.revoked_fingerprints, ["bb"]);
    }

    #[test]
    fn list_rejects_an_uninstalled_system_after_config_init() {
        // ARRANGE
        let _initialized = config::init();

        // ACT
        let Err(error) = list(false) else {
            panic!("uninstalled system must be rejected");
        };

        // ASSERT
        assert_eq!(error.code(), Code::NotInstalled);
    }
}
