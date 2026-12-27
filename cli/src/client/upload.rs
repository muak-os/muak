//! File upload functionality for VM images and kernels.

use core::time::Duration;
use std::path::Path;

use anyhow::Result;
use api::route::Method;
use api::vm::UploadResponse;
use api_http::body::{Body, File};
use api_http::client::Client;
use percent_encoding::NON_ALPHANUMERIC;

pub(crate) const UPLOAD_TIMEOUT: Duration = Duration::from_secs(3600);

/// Uploads a file to the server using a raw HTTP/2 PUT body.
///
/// # Errors
///
/// Returns an error if the file cannot be opened, the upload fails, or the
/// server returns an error response.
pub async fn upload(
    client: &mut Client,
    file_path: &str,
    vm_id: &str,
    target_filename: Option<&str>,
) -> Result<String> {
    send_with_timeout(client, file_path, vm_id, target_filename, UPLOAD_TIMEOUT).await
}

/// Uploads a file with an explicit request timeout.
///
/// # Errors
///
/// Returns an error if the file cannot be opened, the upload fails, or the
/// server returns an error response.
pub async fn send_with_timeout(
    client: &mut Client,
    file_path: &str,
    vm_id: &str,
    target_filename: Option<&str>,
    timeout: Duration,
) -> Result<String> {
    let filename = target_filename.map_or_else(
        || {
            Path::new(file_path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("file")
                .to_owned()
        },
        str::to_owned,
    );
    let encoded = percent_encoding::utf8_percent_encode(&filename, NON_ALPHANUMERIC);
    let path = format!("/v1/vms/{vm_id}/files?filename={encoded}");
    let body = Body::File(File::open(Path::new(file_path))?);
    let request =
        api_http::client::raw_request(Method::Put, &path, "application/octet-stream", body)?;
    let response: UploadResponse = client.call(request, timeout).await?;

    Ok(response.path)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    #[test]
    fn upload_timeout_matches_contract() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(super::UPLOAD_TIMEOUT, Duration::from_secs(3600));
    }
}
