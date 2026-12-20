//! Remote OCI registry pull orchestration.

pub mod cache;
pub(crate) mod content;
pub mod demux;
pub mod download;
pub mod entries;
pub mod extract;
pub mod fetch;
pub(crate) mod layer;
pub mod lazy;
pub mod parallel;
pub mod paths;
pub(crate) mod resolve;
pub(crate) mod scan;
pub mod session;
pub mod toc;

use alloc::collections::BTreeMap;

use oci::arch::Arch;
use oci_client::client::Client;

use crate::error::Result;
use crate::progress::Reporter;
use crate::runtime;
use crate::signature::Verification;

/// Where pull data may be read from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strategy {
    /// Digest references use the cache first, with the registry on a miss.
    #[default]
    Network,
    /// Registry for tag references, cache for everything else.
    Refresh,
    /// Cache only; any miss is an error.
    CacheOnly,
}

/// Resolution of a pull to one platform manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolution {
    /// Resolved platform manifest digest.
    pub digest: String,
    /// Number of layers in the platform manifest.
    pub layers: usize,
}

/// Fetch the manifest annotations of the platform manifest matching `arch` under `strategy`.
///
/// # Errors
///
/// Returns an error if the HTTP transport cannot be built, the manifest cannot
/// be fetched, a cache-only miss occurs, or signature verification fails.
pub fn annotations(
    reference: &str,
    arch: &Arch,
    verification: Option<&Verification<'_>>,
    strategy: Strategy,
) -> Result<BTreeMap<String, String>> {
    runtime::runtime()?.block_on(async {
        let client = Client::local(reference)?;
        let cache = cache::Store::new();
        let content = content::Content::new();
        let json = resolve::platform_manifest_json(
            &client,
            &cache,
            &content,
            arch,
            verification,
            strategy,
        )
        .await?;
        let parsed = oci::manifest::parse(&json)?;

        Ok(parsed.annotations.unwrap_or_default().into_iter().collect())
    })
}

/// Stream file data from an OCI image under `strategy`.
///
/// # Errors
///
/// Returns an error if the image cannot be fetched, a cache-only miss occurs, signature
/// verification fails, a layer cannot be decompressed, or the handler returns an error.
pub fn files<F>(
    reference: &str,
    arch: &Arch,
    verification: Option<&Verification<'_>>,
    strategy: Strategy,
    reporter: &dyn Reporter,
    handler: F,
) -> Result<Resolution>
where
    F: FnMut(entries::FileEntry<'_>) -> Result<()>,
{
    let session = session::open(reference, arch, verification, strategy)?;
    let resolution = Resolution {
        digest: session.digest().to_owned(),
        layers: session.layers().len(),
    };
    session.walk(reporter, handler)?;

    Ok(resolution)
}
