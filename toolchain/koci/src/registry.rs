//! Registry client construction and manifest operations.

use oci::digest::sha256_hex;
use oci_client::auth::Access;
use oci_client::client::Client;
use oci_client::{http, manifest, tags};

use crate::error::Result;
use crate::runtime;

/// Establish an anonymous registry session for `reference` with `access`.
///
/// # Errors
///
/// Returns an error when the reference cannot be parsed or the registry handshake fails.
pub(crate) async fn connect(reference: &str, access: Access) -> Result<Client> {
    let client = Client::new(reference, access, None).await?;

    Ok(client)
}

/// Resolve `reference` to the `sha256:<hex>` digest of its manifest.
///
/// # Errors
///
/// Returns an error when the client cannot be built or the manifest cannot be fetched.
pub fn manifest_digest(reference: &str) -> Result<String> {
    runtime::runtime()?.block_on(async {
        let client = connect(reference, Access::Pull).await?;
        let body = manifest::fetch(&client, client.image().manifest_ref.as_str()).await?;

        Ok(format!("sha256:{}", sha256_hex(&body)))
    })
}

/// Check whether a manifest reference exists in its registry.
///
/// # Errors
///
/// Returns an error when the reference cannot be parsed or the registry handshake fails.
pub fn manifest_exists(reference: &str) -> Result<bool> {
    runtime::runtime()?.block_on(async {
        let client = connect(reference, Access::Pull).await?;
        let url = manifest::build_url(client.image(), client.image().manifest_ref.as_str());
        let response = http::head_any_status(client.http(), &url, client.authorization()).await?;

        Ok(response.status().as_u16() == 200)
    })
}

/// List every tag of the repository in `reference`, following pagination.
///
/// # Errors
///
/// Returns an error when the reference cannot be parsed or the listing fails.
pub fn tags(reference: &str) -> Result<Vec<String>> {
    runtime::runtime()?.block_on(async {
        let client = connect(reference, Access::Pull).await?;

        Ok(tags::list(&client).await?)
    })
}

/// Borrow the UTF-8 text of a fetched manifest.
///
/// # Errors
///
/// Returns an error when the manifest bytes are not UTF-8.
#[cfg(any(feature = "pull", feature = "sign"))]
pub(crate) fn manifest_text(bytes: &[u8]) -> Result<&str> {
    core::str::from_utf8(bytes)
        .map_err(|error| crate::error::KociError::Pull(format!("manifest is not UTF-8: {error}")))
}
