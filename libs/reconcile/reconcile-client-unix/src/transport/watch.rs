//! Watch stream opening over the raw client.

use reconcile_api_unix::client::LineStream;

use super::{ApiClient, raw, response};
use crate::error::ClientError;
use crate::path;

pub(super) async fn watch(
    client: &mut ApiClient,
    api_version: &str,
    collection: &str,
    from: u64,
) -> Result<LineStream, ClientError> {
    let response = raw(client)
        .stream(&path::watch(api_version, collection, from))
        .await?;
    let status = response.status;
    let mut lines = response.lines;
    if (200..300).contains(&status) {
        return Ok(lines);
    }
    let body = response::read_stream_body(&mut lines).await?;

    Err(ClientError::Api(response::api_error(
        status,
        body.as_bytes(),
    )))
}
