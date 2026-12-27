//! Route resolution and dispatch for the granola HTTP API.

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::route::{Lookup, Method, Route, Service};
use api_http::body::Body;
use granola_api_io::{Snapshot, Source};
use hyper::body::Incoming;
use hyper::{Request, Response};
use tokio::sync::watch;

use crate::{log, service};

pub(crate) struct Router<R> {
    reader: R,
    status: watch::Receiver<Snapshot>,
}

impl<R> Router<R> {
    pub(crate) const fn new(reader: R, status: watch::Receiver<Snapshot>) -> Self {
        Self { reader, status }
    }
}

impl<R: Source> Router<R> {
    pub(crate) async fn handle(
        &self,
        request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        let method = Method::parse(request.method().as_str());
        let route = select(method, request.uri().path())?;

        if route.endpoint == Endpoint::Logs {
            log::list(&self.reader, request.uri().query()).await
        } else if route.endpoint == Endpoint::LogsFollow {
            log::follow(&self.reader, request.uri().query()).await
        } else if route.endpoint == Endpoint::Services {
            service::list(&self.status, request.uri().query())
        } else {
            Err(ApiError::not_found("route not found"))
        }
    }
}

fn select(method: Option<Method>, path: &str) -> Result<&'static Route, ApiError> {
    let Some(method) = method else {
        return Err(ApiError::not_found("route not found"));
    };

    match api::route::resolve(method, path) {
        Lookup::Found { route, .. } if is_granola(route) => Ok(route),
        Lookup::Found { .. } | Lookup::NotFound => Err(ApiError::not_found("route not found")),
        Lookup::MethodNotAllowed => {
            if granola_path_known(path) {
                Err(ApiError::method_not_allowed("method not allowed"))
            } else {
                Err(ApiError::not_found("route not found"))
            }
        }
    }
}

fn granola_path_known(path: &str) -> bool {
    [Method::Get, Method::Post, Method::Put, Method::Delete]
        .into_iter()
        .any(|method| {
            matches!(
                api::route::resolve(method, path),
                Lookup::Found { route, .. } if is_granola(route)
            )
        })
}

const fn is_granola(route: &Route) -> bool {
    matches!(route.service, Service::Log | Service::ServiceState)
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn select_dispatches_granola_endpoints_and_preserves_404_and_405() {
        // ARRANGE
        let get = Some(Method::Get);
        let post = Some(Method::Post);
        let logs_path = "/v1/logs";

        // ACT
        let logs = select(get, logs_path);
        let services = select(get, "/v1/services");
        let foreign = select(get, "/v1/version");
        let wrong_method = select(post, logs_path);
        let unsupported = select(None, logs_path);

        // ASSERT
        assert_eq!(logs.map(|route| route.endpoint), Ok(Endpoint::Logs));
        assert_eq!(services.map(|route| route.endpoint), Ok(Endpoint::Services));
        assert_eq!(
            foreign.err().map(|error| error.code()),
            Some(Code::NotFound)
        );
        assert_eq!(
            wrong_method.err().map(|error| error.code()),
            Some(Code::MethodNotAllowed)
        );
        assert_eq!(
            unsupported.err().map(|error| error.code()),
            Some(Code::NotFound)
        );
    }
}
