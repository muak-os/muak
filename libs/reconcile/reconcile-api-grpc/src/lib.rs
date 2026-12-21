//! gRPC transport adapter for the reconcile API.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

mod error;
mod keys;
mod list;
mod service;
mod watch;

#[expect(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::arbitrary_source_item_ordering,
    clippy::as_conversions,
    clippy::clone_on_ref_ptr,
    clippy::default_trait_access,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::inline_modules,
    clippy::missing_const_for_fn,
    clippy::must_use_without_reason,
    clippy::std_instead_of_core,
    clippy::too_many_lines,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
mod proto {
    pub(crate) mod reconcile {
        tonic::include_proto!("muak.reconcile.v1");
    }
}

use alloc::sync::Arc;

use reconcile_api::api::Api;
use service::GrpcService;
use tokio::net::UnixListener;
use tokio_stream::wrappers::UnixListenerStream;
use tonic::transport::Server;

/// Serves the reconcile gRPC service on an already bound Unix listener.
///
/// # Errors
///
/// Returns an error when the server stops with a transport failure.
pub async fn serve(listener: UnixListener, api: Arc<Api>) -> Result<(), tonic::transport::Error> {
    Server::builder()
        .add_service(
            proto::reconcile::reconcile_service_server::ReconcileServiceServer::new(
                GrpcService::new(api),
            ),
        )
        .serve_with_incoming(UnixListenerStream::new(listener))
        .await
}
