//! gRPC handler listing the authorized users.

use tonic::{Response, Status};

use super::super::proto::auth::{AuthorizedUser, ListUsersResponse};
use crate::enrollment;

pub(super) fn list() -> Result<Response<ListUsersResponse>, Status> {
    let auth = match enrollment::users::state() {
        Ok(Some(auth)) => auth,
        Ok(None) => {
            return Err(Status::failed_precondition(
                "System not installed - auth config not available",
            ));
        }
        Err(error) => return Err(Status::internal(error.to_string())),
    };

    let users = auth
        .users
        .iter()
        .map(|user| AuthorizedUser {
            fingerprint: user.fingerprint.clone(),
            permissions: config::permission::collapse(&user.permissions),
        })
        .collect();

    let revoked_fingerprints = auth.revoked.clone();

    Ok(Response::new(ListUsersResponse {
        users,
        revoked_fingerprints,
    }))
}
