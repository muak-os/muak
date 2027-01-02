//! System power daemon for Muak.

mod reboot;
mod shutdown;

use core::future::Ready;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::route::{Lookup, Service};
use api_http::body::Body;
use api_http::query::Query;
use hyper::body::Incoming;
use hyper::{Request, Response};

#[granola_service::service("powerd")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    let mut listeners = granola_service::socket::listeners()?;
    let listener = listeners.take("api")?;

    notifier.ready()?;

    api_http::server::serve_unix(
        listener,
        handle_request,
        granola_service::signal::shutdown(),
        |message| kmsg::error!("{message}"),
    )
    .await?;

    Ok(())
}

fn handle_request(req: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
    core::future::ready(respond(req))
}

fn respond(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
    let (parts, _body) = req.into_parts();
    let path = parts.uri.path().to_owned();
    let route = match api::route::resolve_request(parts.method.as_str(), &path) {
        Lookup::Found { route, .. } if route.service == Service::Power => route,
        Lookup::Found { .. } | Lookup::NotFound => {
            return Err(ApiError::not_found("route not found"));
        }
        Lookup::MethodNotAllowed => {
            return Err(ApiError::method_not_allowed("method not allowed"));
        }
    };
    let _query = Query::parse(parts.uri.query(), route.endpoint.allowed_query())?;

    dispatch(route.endpoint)
}

fn dispatch(endpoint: Endpoint) -> Result<Response<Body>, ApiError> {
    match endpoint {
        Endpoint::Reboot => Ok(reboot::handle()),
        Endpoint::Shutdown => Ok(shutdown::handle()),
        Endpoint::Version
        | Endpoint::CsrSubmit
        | Endpoint::CsrStatus
        | Endpoint::CsrList
        | Endpoint::CsrApprove
        | Endpoint::UserRevoke
        | Endpoint::UserList
        | Endpoint::EnrollmentAck
        | Endpoint::Logs
        | Endpoint::LogsFollow
        | Endpoint::Security
        | Endpoint::Services
        | Endpoint::InstallPlan
        | Endpoint::Install
        | Endpoint::UpdatePrepare
        | Endpoint::UpdateApply
        | Endpoint::UpdateStatus
        | Endpoint::Disks
        | Endpoint::DiskWipePreview
        | Endpoint::DiskWipe
        | Endpoint::Config
        | Endpoint::ConfigDefault
        | Endpoint::ConfigHistory
        | Endpoint::ConfigSnapshot
        | Endpoint::RollbackHistory
        | Endpoint::Reset
        | Endpoint::VmCreate
        | Endpoint::VmStart
        | Endpoint::VmStop
        | Endpoint::VmDelete
        | Endpoint::VmGet
        | Endpoint::VmList
        | Endpoint::VmUpload
        | Endpoint::VmSerialLog => Err(ApiError::not_found("route not found")),
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use api::endpoint::Endpoint;
    use api::error::Code;
    use api::route::Method;
    use api_http::client::Client;
    use hyper::StatusCode;
    use tokio::net::UnixStream;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(1);

    async fn connect() -> (Client, tokio::task::JoinHandle<()>) {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let server = tokio::spawn(async move {
            let _result = api_http::server::serve_connection(server_stream, handle_request).await;
        });
        let client = api_http::client::handshake(client_stream, TIMEOUT)
            .await
            .expect("client handshake");

        (client, server)
    }

    async fn send_error_request(client: &mut Client, request: Request<Body>) -> (u16, Code) {
        let response = client.send(request).await.expect("api response");
        let status = response.status().as_u16();
        let error = api_http::json::expect::<api::version::Info>(response)
            .await
            .expect_err("expected error response");

        (status, error.code())
    }

    #[tokio::test(start_paused = true)]
    async fn power_endpoints_return_no_content() {
        // ARRANGE
        // Paused time keeps scheduled power actions pending.

        // ACT
        let reboot = dispatch(Endpoint::Reboot);
        let shutdown = dispatch(Endpoint::Shutdown);

        // ASSERT
        assert_eq!(
            reboot.expect("reboot response").status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            shutdown.expect("shutdown response").status(),
            StatusCode::NO_CONTENT
        );
    }

    #[tokio::test]
    async fn non_power_routes_are_rejected() {
        // ARRANGE
        let (mut client, server) = connect().await;
        let version =
            api_http::client::empty_request(Method::Get, "/v1/version").expect("version request");
        let logs = api_http::client::empty_request(Method::Get, "/v1/logs").expect("logs request");
        let unknown =
            api_http::client::empty_request(Method::Get, "/v1/unknown").expect("unknown request");

        // ACT
        let results = [
            send_error_request(&mut client, version).await,
            send_error_request(&mut client, logs).await,
            send_error_request(&mut client, unknown).await,
        ];

        // ASSERT
        let not_found = (Code::NotFound.http_status(), Code::NotFound);
        assert_eq!(results, [not_found; 3]);
        server.abort();
    }

    #[tokio::test]
    async fn wrong_method_returns_method_not_allowed() {
        // ARRANGE
        let (mut client, server) = connect().await;
        let reboot =
            api_http::client::empty_request(Method::Get, "/v1/power/reboot").expect("reboot");
        let shutdown =
            api_http::client::empty_request(Method::Get, "/v1/power/shutdown").expect("shutdown");

        // ACT
        let results = [
            send_error_request(&mut client, reboot).await,
            send_error_request(&mut client, shutdown).await,
        ];

        // ASSERT
        let method_not_allowed = (Code::MethodNotAllowed.http_status(), Code::MethodNotAllowed);
        assert_eq!(results, [method_not_allowed; 2]);
        server.abort();
    }
}
