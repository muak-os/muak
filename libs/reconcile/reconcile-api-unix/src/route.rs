//! Literal path parsing and method checks for the reconcile API routes.

use hyper::Method;
use reconcile_api::api::Api;
use reconcile_api::errors::ApiError;

use crate::response::Rejection;

/// Endpoint resolved from one request path and method.
#[derive(Clone, Copy)]
pub(crate) enum Endpoint<'a> {
    /// The catalog route.
    Catalog,
    /// The apply route.
    Apply,
    /// A collection list or watch route.
    Collection {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
    },
    /// A single resource read route.
    Get {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
        /// Resource name slice.
        name: &'a str,
    },
    /// A resource delete route.
    Delete {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
        /// Resource name slice.
        name: &'a str,
    },
    /// A status update route.
    Status {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
        /// Resource name slice.
        name: &'a str,
    },
    /// A finalizer update route.
    Finalizers {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
        /// Resource name slice.
        name: &'a str,
    },
}

/// Resolves a raw request path and method into one route or a rejection.
pub(crate) fn parse<'a>(
    api: &Api,
    path: &'a str,
    method: &Method,
) -> Result<Endpoint<'a>, Rejection> {
    if path == "/apis" {
        return allow(Endpoint::Catalog, *method == Method::GET);
    }
    if path == "/apply" {
        return allow(Endpoint::Apply, *method == Method::POST);
    }
    let Some(tail) = path.strip_prefix("/apis/") else {
        return Err(ApiError::NotFound.into());
    };

    parse_tail(api, tail, method)
}

fn parse_tail<'a>(api: &Api, tail: &'a str, method: &Method) -> Result<Endpoint<'a>, Rejection> {
    let Some((group, after_group)) = tail.split_once('/') else {
        return Err(ApiError::NotFound.into());
    };
    let Some((version, after_version)) = after_group.split_once('/') else {
        return Err(ApiError::NotFound.into());
    };
    if group.is_empty() || version.is_empty() {
        return Err(ApiError::NotFound.into());
    }
    let Some(api_version) = tail
        .strip_suffix(after_version)
        .and_then(|prefix| prefix.strip_suffix('/'))
    else {
        return Err(ApiError::NotFound.into());
    };
    let mut parts = after_version.split('/');
    let alias = parts.next().unwrap_or("");
    let second = parts.next();
    let third = parts.next();
    if alias.is_empty() || parts.next().is_some() {
        return Err(ApiError::NotFound.into());
    }

    match (second, third) {
        (Some(name), Some(suffix)) => subresource(api, api_version, alias, name, suffix, method),
        (Some(name), None) => resource(api, api_version, alias, name, method),
        (None, None) => collection(api, api_version, alias, method),
        (None, Some(_suffix)) => Err(ApiError::NotFound.into()),
    }
}

fn collection<'a>(
    api: &Api,
    api_version: &'a str,
    collection: &'a str,
    method: &Method,
) -> Result<Endpoint<'a>, Rejection> {
    api.resolve(api_version, collection)?;
    let endpoint = Endpoint::Collection {
        api_version,
        collection,
    };

    allow(endpoint, *method == Method::GET)
}

fn resource<'a>(
    api: &Api,
    api_version: &'a str,
    collection: &'a str,
    name: &'a str,
    method: &Method,
) -> Result<Endpoint<'a>, Rejection> {
    if name.is_empty() {
        return Err(ApiError::NotFound.into());
    }
    api.resolve(api_version, collection)?;

    match *method {
        Method::GET => Ok(Endpoint::Get {
            api_version,
            collection,
            name,
        }),
        Method::DELETE => Ok(Endpoint::Delete {
            api_version,
            collection,
            name,
        }),
        _ => Err(Rejection::MethodNotAllowed),
    }
}

fn subresource<'a>(
    api: &Api,
    api_version: &'a str,
    collection: &'a str,
    name: &'a str,
    suffix: &str,
    method: &Method,
) -> Result<Endpoint<'a>, Rejection> {
    if name.is_empty() || !matches!(suffix, "status" | "finalizers") {
        return Err(ApiError::NotFound.into());
    }
    api.resolve(api_version, collection)?;
    let endpoint = if suffix == "status" {
        Endpoint::Status {
            api_version,
            collection,
            name,
        }
    } else {
        Endpoint::Finalizers {
            api_version,
            collection,
            name,
        }
    };

    allow(endpoint, *method == Method::PUT)
}

const fn allow(endpoint: Endpoint<'_>, allowed: bool) -> Result<Endpoint<'_>, Rejection> {
    if allowed {
        Ok(endpoint)
    } else {
        Err(Rejection::MethodNotAllowed)
    }
}
