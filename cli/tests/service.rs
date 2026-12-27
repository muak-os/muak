//! Integration tests for the `service` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::service::{Health, List, State, Status};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::service::{Action, fetch_with_timeout, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn list_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/services" || uri.query().is_some() {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }
        let states = vec![state("alpha", Status::Ready, 0), unreported("beta")];

        core::future::ready(api_http::json::response(StatusCode::OK, &List { states }))
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    fn state(name: &str, status: Status, restarts: u32) -> State {
        State {
            name: name.to_owned(),
            status,
            restarts,
            pid: Some(42_i32),
            health: Some(Health::Healthy),
            last_message: None,
        }
    }

    fn unreported(name: &str) -> State {
        State {
            pid: None,
            health: None,
            ..state(name, Status::Pending, 0)
        }
    }

    #[tokio::test]
    async fn http_service_list_uses_typed_states() {
        // ARRANGE
        let server = MockHttpServer::start(list_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let list_result = handle(&mut client, Action::List, &console).await;
        let status_result = handle(
            &mut client,
            Action::Status {
                name: "alpha".to_owned(),
            },
            &console,
        )
        .await;
        let missing_result = handle(
            &mut client,
            Action::Status {
                name: "missing".to_owned(),
            },
            &console,
        )
        .await;

        // ASSERT
        list_result.expect("service list should succeed");
        status_result.expect("service status should succeed");
        assert!(
            missing_result
                .expect_err("missing service must fail")
                .to_string()
                .contains("missing")
        );
        server.shutdown().await;
    }

    #[tokio::test]
    async fn service_timeout_maps_to_api_timeout() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler);
        let mut client = server.connect().await;

        // ACT
        let error = fetch_with_timeout(&mut client, Duration::from_millis(20))
            .await
            .expect_err("stalled service call must time out");
        drop(server);

        // ASSERT
        let api_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("API error in chain");
        assert_eq!(api_error.code(), Code::Timeout);
    }
}
