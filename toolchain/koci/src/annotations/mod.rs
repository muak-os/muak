//! OCI manifest annotation commands.

use oci::digest::sha256_hex;
use oci_client::auth::Access;
use oci_client::client::Client;
use oci_client::manifest;
use p384::ecdsa::SigningKey;

use crate::error::{KociError, Result};
use crate::{registry, runtime, signature};

/// One manifest rewrite.
#[derive(Clone, Copy)]
enum Mutation<'a> {
    /// Sign the canonical manifest payload with `key`.
    Sign {
        key: &'a SigningKey,
        annotation: &'a str,
    },
}

impl Mutation<'_> {
    /// Transform one manifest, returning its new body and content type.
    fn transform(self, _client: &Client, manifest_json: &str) -> Result<(Vec<u8>, String)> {
        match self {
            Mutation::Sign { key, annotation } => signature::inject(manifest_json, key, annotation),
        }
    }
}

/// Sign an OCI image manifest in the registry under `annotation`.
///
/// # Errors
///
/// Returns an error if the manifest cannot be fetched, signed, or pushed.
pub fn sign(reference: &str, privkey_pem: &str, annotation: &str) -> Result<()> {
    let key = signature::parse_pem_private_key(privkey_pem)?;

    runtime::runtime()?.block_on(rewrite(
        reference,
        Mutation::Sign {
            key: &key,
            annotation,
        },
    ))
}

async fn rewrite(reference: &str, mutation: Mutation<'_>) -> Result<()> {
    let client = registry::connect(reference, Access::PullPush).await?;
    let root_bytes = manifest::fetch(&client, &client.image().manifest_ref).await?;
    let root_json = registry::manifest_text(&root_bytes)?;
    let mut manifest = oci::manifest::parse(root_json)?;

    let Some(descriptors) = manifest
        .manifests
        .as_mut()
        .filter(|entries| !entries.is_empty())
    else {
        let (body, content_type) = mutation.transform(&client, root_json)?;

        return Ok(
            manifest::put(&client, &client.image().manifest_ref, &content_type, body).await?,
        );
    };

    for descriptor in descriptors {
        let platform_bytes = manifest::fetch(&client, &descriptor.digest).await?;
        let platform_json = registry::manifest_text(&platform_bytes)?;
        let (body, content_type) = mutation.transform(&client, platform_json)?;
        let digest = format!("sha256:{}", sha256_hex(&body));
        let size = u64::try_from(body.len()).map_err(|error| {
            KociError::PushError(format!("manifest size out of range: {error}"))
        })?;
        manifest::put(&client, &digest, &content_type, body).await?;
        descriptor.digest = digest;
        descriptor.size = Some(size);
    }

    let index_json = serde_json::to_string(&manifest)?;
    let (body, content_type) = mutation.transform(&client, &index_json)?;

    manifest::put(&client, &client.image().manifest_ref, &content_type, body).await?;

    Ok(())
}
