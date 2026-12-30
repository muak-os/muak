//! HTTP/2 Unix socket client wrapper and transport-neutral trait adapter.

mod api;
mod ops;
mod watch;

use crate::raw::Client;

/// Connected reconcile API client requiring literal URI-safe ASCII resource names and tokens.
pub struct ApiClient {
    client: Client,
}

pub(super) const fn raw(client: &mut ApiClient) -> &mut Client {
    &mut client.client
}
