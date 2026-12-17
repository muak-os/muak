//! Literal path matching for the transport routes.

use reconcile_api::api::Api;
use reconcile_store::store::Store;

pub(crate) enum Endpoint<'a> {
    Catalog,
    Apply,
    Collection {
        api_version: &'a str,
        plural: &'a str,
    },
    Resource {
        api_version: &'a str,
        plural: &'a str,
        name: &'a str,
    },
    Status {
        api_version: &'a str,
        plural: &'a str,
        name: &'a str,
    },
}

pub(crate) fn parse<'a, S: Store + Send>(api: &Api<S>, path: &'a str) -> Option<Endpoint<'a>> {
    if path == "/apis" {
        return Some(Endpoint::Catalog);
    }
    if path == "/apply" {
        return Some(Endpoint::Apply);
    }
    let rest = path.strip_prefix("/apis/")?;
    if let Some(before) = rest.strip_suffix("/status")
        && let Some((api_version, plural, name)) = split_resource(before)
        && api.resolve(api_version, plural).is_ok()
    {
        return Some(Endpoint::Status {
            api_version,
            plural,
            name,
        });
    }
    if let Some((api_version, plural, name)) = split_resource(rest)
        && api.resolve(api_version, plural).is_ok()
    {
        return Some(Endpoint::Resource {
            api_version,
            plural,
            name,
        });
    }
    if let Some((api_version, plural)) = split_collection(rest)
        && api.resolve(api_version, plural).is_ok()
    {
        return Some(Endpoint::Collection {
            api_version,
            plural,
        });
    }

    None
}

fn split_resource(rest: &str) -> Option<(&str, &str, &str)> {
    let mut parts = rest.rsplitn(3, '/');
    let name = parts.next()?;
    let plural = parts.next()?;
    let api_version = parts.next()?;
    valid(api_version, plural, name)
}

fn split_collection(rest: &str) -> Option<(&str, &str)> {
    let (api_version, plural) = rest.rsplit_once('/')?;
    if api_version.is_empty() || plural.is_empty() {
        return None;
    }

    Some((api_version, plural))
}

const fn valid<'a>(
    api_version: &'a str,
    plural: &'a str,
    name: &'a str,
) -> Option<(&'a str, &'a str, &'a str)> {
    if api_version.is_empty() || plural.is_empty() || name.is_empty() {
        return None;
    }

    Some((api_version, plural, name))
}
