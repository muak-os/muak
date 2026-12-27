//! Route resolution and dispatch for the granola HTTP API.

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

        match route.pattern {
            "/v1/logs" => log::list(&self.reader, request.uri().query()).await,
            "/v1/logs/follow" => log::follow(&self.reader, request.uri().query()).await,
            "/v1/services" => service::list(&self.status, request.uri().query()),
            _ => Err(ApiError::not_found("route not found")),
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
