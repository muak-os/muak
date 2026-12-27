//! Integration tests for the `security` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api::security::{SecureBootDeviation, SecureBootState, State};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::security::{Action, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn response(
        secure_boot: SecureBootState,
        config_enabled: bool,
        deviation: SecureBootDeviation,
    ) -> State {
        State {
            secure_boot,
            setup_mode: true,
            config_enabled,
            deviation,
        }
    }

    fn state_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET" || parts.uri.path() != "/v1/security" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &response(SecureBootState::Enabled, true, SecureBootDeviation::None),
        ))
    }

    #[tokio::test]
    async fn security_command_reads_typed_state() {
        // ARRANGE
        let server = MockHttpServer::start(state_handler);
        let mut client = server.connect().await;

        // ACT
        let result = handle(
            &mut client,
            Action::State,
            &Console::detect(Flags::default()),
        )
        .await;

        // ASSERT
        result.expect("security state should succeed");
        server.shutdown().await;
    }
}
