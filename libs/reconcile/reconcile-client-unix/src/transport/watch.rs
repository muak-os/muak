//! Watch stream opening over the raw client.

use reconcile_client::error::ApiCallError;
use reconcile_client::path;

use super::{ApiClient, ops, raw};
use crate::error::ClientError;
use crate::raw::LineStream;

pub(super) async fn open(
    client: &mut ApiClient,
    api_version: &str,
    collection: &str,
    from: u64,
) -> Result<LineStream, ClientError> {
    let path = path::watch(api_version, collection, from)?;
    let response = raw(client).stream(&path).await?;
    let status = response.status;
    let mut lines = response.lines;
    if (200..300).contains(&status) {
        return Ok(lines);
    }
    let body = ops::read_stream_body(&mut lines).await?;

    Err(ClientError::Api(ApiCallError::from_response(
        status,
        body.as_bytes(),
    )))
}
