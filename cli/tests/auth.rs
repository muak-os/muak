//! Integration tests for the `auth` HTTP commands.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::auth::{ApproveCsrResponse, PendingCsr, PendingCsrs, SubmitCsrResponse, User, Users};
    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::auth::enroll::submit_csr;
    use muakctl::commands::auth::{Action, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn map_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("POST", "/v1/auth/csrs") => core::future::ready(api_http::json::response(
                StatusCode::CREATED,
                &SubmitCsrResponse {
                    fingerprint: "fp".to_owned(),
                },
            )),
            ("GET", "/v1/auth/csrs") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &PendingCsrs {
                    csrs: vec![PendingCsr {
                        fingerprint: "abcdef1234567890".to_owned(),
                        submitted_at: "1".to_owned(),
                    }],
                },
            )),
            ("POST", "/v1/auth/csrs/abcdef1234567890/approve") => {
                core::future::ready(api_http::json::response(
                    StatusCode::OK,
                    &ApproveCsrResponse {
                        cert_pem: "cert".to_owned(),
                    },
                ))
            }
            ("GET", "/v1/auth/users") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &Users {
                    users: vec![User {
                        fingerprint: "abcdef1234567890".to_owned(),
                        permissions: vec!["admin".to_owned()],
                    }],
                    revoked_fingerprints: vec![],
                },
            )),
            ("DELETE", "/v1/auth/users/abcdef1234567890") => {
                core::future::ready(Ok(api_http::json::no_content()))
            }
            _ => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[tokio::test]
    async fn auth_commands_use_typed_http_endpoints() {
        // ARRANGE
        let server = MockHttpServer::start(map_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let submitted = submit_csr(&mut client, "csr".to_owned()).await;
        let requests = handle(&mut client, Action::Requests, &console).await;
        let approve = handle(
            &mut client,
            Action::Approve {
                fingerprint: "abcdef".to_owned(),
                permissions: "admin".to_owned(),
            },
            &console,
        )
        .await;
        let list = handle(&mut client, Action::List, &console).await;
        let revoke = handle(
            &mut client,
            Action::Revoke {
                fingerprint: "abcdef".to_owned(),
            },
            &console,
        )
        .await;

        // ASSERT
        assert_eq!(submitted.expect("submit").fingerprint, "fp");
        requests.expect("requests");
        approve.expect("approve");
        list.expect("list");
        revoke.expect("revoke");
        server.shutdown().await;
    }
}
