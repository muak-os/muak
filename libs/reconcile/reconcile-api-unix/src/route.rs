//! Literal path parsing for the reconcile API routes.

use hyper::Method;
use reconcile_api::api::Api;
use reconcile_api::errors::ApiError;

/// Resolved request target with borrowed path slices.
#[derive(Clone, Copy)]
pub(crate) enum Target<'a> {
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
    /// A single resource route.
    Resource {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
        /// Resource name slice.
        name: &'a str,
    },
    /// A status subresource route.
    Status {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
        /// Resource name slice.
        name: &'a str,
    },
    /// A finalizers subresource route.
    Finalizers {
        /// API version slice.
        api_version: &'a str,
        /// Collection alias slice.
        collection: &'a str,
        /// Resource name slice.
        name: &'a str,
    },
}

/// Method-specific action resolved from a known target.
#[derive(Clone, Copy)]
pub(crate) enum Action<'a> {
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

/// Resolves a raw request path into one known route or [`ApiError::NotFound`].
pub(crate) fn parse<'a>(api: &Api, path: &'a str) -> Result<Target<'a>, ApiError> {
    if path == "/apis" {
        return Ok(Target::Catalog);
    }
    if path == "/apply" {
        return Ok(Target::Apply);
    }
    let Some(tail) = path.strip_prefix("/apis/") else {
        return Err(ApiError::NotFound);
    };
    if let Some(target) = parse_suffix(api, tail) {
        return Ok(target);
    }
    if let Some((api_version, collection)) = split_collection(tail)
        && api.resolve(api_version, collection).is_ok()
    {
        return Ok(Target::Collection {
            api_version,
            collection,
        });
    }
    if let Some((api_version, collection, name)) = split_resource(tail)
        && api.resolve(api_version, collection).is_ok()
    {
        return Ok(Target::Resource {
            api_version,
            collection,
            name,
        });
    }

    Err(ApiError::NotFound)
}

/// Resolves the method-specific action for a known target, or `None` when disallowed.
pub(crate) fn action<'a>(target: Target<'a>, method: &Method) -> Option<Action<'a>> {
    match target {
        Target::Catalog if *method == Method::GET => Some(Action::Catalog),
        Target::Apply if *method == Method::POST => Some(Action::Apply),
        Target::Collection {
            api_version,
            collection,
        } if *method == Method::GET => Some(Action::Collection {
            api_version,
            collection,
        }),
        Target::Resource {
            api_version,
            collection,
            name,
        } if *method == Method::GET => Some(Action::Get {
            api_version,
            collection,
            name,
        }),
        Target::Resource {
            api_version,
            collection,
            name,
        } if *method == Method::DELETE => Some(Action::Delete {
            api_version,
            collection,
            name,
        }),
        Target::Status {
            api_version,
            collection,
            name,
        } if *method == Method::PUT => Some(Action::Status {
            api_version,
            collection,
            name,
        }),
        Target::Finalizers {
            api_version,
            collection,
            name,
        } if *method == Method::PUT => Some(Action::Finalizers {
            api_version,
            collection,
            name,
        }),
        Target::Catalog
        | Target::Apply
        | Target::Collection { .. }
        | Target::Resource { .. }
        | Target::Status { .. }
        | Target::Finalizers { .. } => None,
    }
}

fn parse_suffix<'a>(api: &Api, tail: &'a str) -> Option<Target<'a>> {
    let (rest, suffix) = tail.rsplit_once('/')?;
    if suffix != "status" && suffix != "finalizers" {
        return None;
    }
    let (rest, name) = rest.rsplit_once('/')?;
    let (api_version, collection) = rest.rsplit_once('/')?;
    if name.is_empty() || api.resolve(api_version, collection).is_err() {
        return None;
    }

    Some(if suffix == "status" {
        Target::Status {
            api_version,
            collection,
            name,
        }
    } else {
        Target::Finalizers {
            api_version,
            collection,
            name,
        }
    })
}

fn split_collection(tail: &str) -> Option<(&str, &str)> {
    let (api_version, collection) = tail.rsplit_once('/')?;
    if api_version.is_empty() || collection.is_empty() {
        return None;
    }

    Some((api_version, collection))
}

fn split_resource(tail: &str) -> Option<(&str, &str, &str)> {
    let (rest, name) = tail.rsplit_once('/')?;
    let (api_version, collection) = rest.rsplit_once('/')?;
    if api_version.is_empty() || collection.is_empty() || name.is_empty() {
        return None;
    }

    Some((api_version, collection, name))
}
