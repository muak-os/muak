#![expect(
    clippy::inline_modules,
    unused_qualifications,
    reason = "generated protobuf modules are included inline"
)]

mod connector;
pub(crate) mod upload;

// The modules below contain machine-generated protobuf/tonic code, so the
// strict workspace lints are allowed here rather than in the generated output.
#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod process_service {
    tonic::include_proto!("muak.process.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod vm_service {
    tonic::include_proto!("muak.vm.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod provision_service {
    tonic::include_proto!("muak.provision.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod auth_service {
    tonic::include_proto!("muak.auth.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod security_service {
    tonic::include_proto!("muak.security.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod log_service {
    tonic::include_proto!("muak.log.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod version_service {
    tonic::include_proto!("muak.version.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod service_service {
    tonic::include_proto!("muak.service.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod reconcile_service {
    tonic::include_proto!("muak.reconcile.v1");
}

use anyhow::{Context as _, Result, bail};
use config::user::ServerContext;
use connector::{PinnedTlsConnector, TofuState, TofuTlsConnector};
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Endpoint, Identity};

/// Connects using a server context with mTLS.
pub(crate) async fn connect(ctx: &ServerContext, timeout_secs: u64) -> Result<Channel> {
    let connect_timeout = core::time::Duration::from_secs(5);
    let request_timeout = core::time::Duration::from_secs(timeout_secs);

    let Some((ca, crt, key)) = ctx.credentials().context("Missing client credentials")? else {
        bail!("Client credentials are required for this operation");
    };

    let ca = Certificate::from_pem(ca);
    let identity = Identity::from_pem(crt, key);

    let tls_config = ClientTlsConfig::new()
        .ca_certificate(ca)
        .identity(identity)
        .domain_name("muak-server");

    let endpoint = Channel::from_shared(format!("https://{}", ctx.endpoint))
        .context("Invalid endpoint")?
        .tls_config(tls_config)
        .context("Failed to configure TLS")?
        .connect_timeout(connect_timeout)
        .timeout(request_timeout);

    endpoint.connect().await.map_err(|e| {
        if is_tls_error(&e) {
            anyhow::anyhow!(
                "TLS handshake failed with {}. \
                 If the server is in maintenance mode, use --insecure.",
                ctx.endpoint,
            )
        } else {
            anyhow::anyhow!("Failed to connect to {}: {}", ctx.endpoint, e)
        }
    })
}

/// Connects via TLS without verifying the server certificate (TOFU model).
pub(crate) async fn connect_tls_insecure(
    server: &str,
    timeout_secs: u64,
) -> Result<(Channel, String)> {
    let connect_timeout = core::time::Duration::from_secs(5);
    let request_timeout = core::time::Duration::from_secs(timeout_secs);

    let state = TofuState::default();
    let connector = TofuTlsConnector::new(server, state.clone())?;

    // Use http:// scheme to bypass tonic's TLS check - our connector handles TLS internally
    let endpoint = Endpoint::from_shared(format!("http://{server}"))
        .context("Invalid server address")?
        .connect_timeout(connect_timeout)
        .timeout(request_timeout);

    let channel = endpoint
        .connect_with_connector(connector)
        .await
        .with_context(|| format!("Failed to connect to {server} (TLS)"))?;

    let fingerprint = state
        .fingerprint()
        .context("Server certificate fingerprint not captured during TLS handshake")?
        .to_owned();

    Ok((channel, fingerprint))
}

/// Connects via TLS with certificate pinning: only accepts a server whose
/// certificate fingerprint matches the provided value.
pub(crate) async fn connect_tls_pinned(
    server: &str,
    timeout_secs: u64,
    expected_fingerprint: &str,
) -> Result<Channel> {
    let connect_timeout = core::time::Duration::from_secs(5);
    let request_timeout = core::time::Duration::from_secs(timeout_secs);

    let connector = PinnedTlsConnector::new(server, expected_fingerprint)?;

    let endpoint = Endpoint::from_shared(format!("http://{server}"))
        .context("Invalid server address")?
        .connect_timeout(connect_timeout)
        .timeout(request_timeout);

    endpoint
        .connect_with_connector(connector)
        .await
        .with_context(|| format!("Failed to connect to {server} (TLS pinned)"))
}

/// Checks if an error (or any of its causes) indicates a TLS handshake failure
/// rather than a network-level issue (connection refused, timeout, etc.).
fn is_tls_error(err: &(dyn core::error::Error + 'static)) -> bool {
    let mut current: Option<&(dyn core::error::Error + 'static)> = Some(err);
    while let Some(e) = current {
        let msg = e.to_string().to_lowercase();
        if msg.contains("certificate")
            || msg.contains("handshake")
            || msg.contains("tls")
            || msg.contains("ssl")
            || msg.contains("unknownca")
            || msg.contains("unknown ca")
        {
            return true;
        }
        current = e.source();
    }
    false
}
