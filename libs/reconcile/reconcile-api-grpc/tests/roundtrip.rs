//! Live Unix socket roundtrip tests for the reconcile gRPC service.

extern crate alloc;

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
    tonic::include_proto!("muak.reconcile.v1");
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::future::Future;
    use core::pin::Pin;
    use core::task::{Context as TaskContext, Poll};
    use core::time::Duration;
    use std::io::Error as IoError;
    use std::path::PathBuf;

    use hyper::Uri;
    use hyper_util::rt::TokioIo;
    use reconcile_api::api::Api;
    use reconcile_api::types::NoPersistence;
    use reconcile_api_grpc::serve;
    use reconcile_core::definition::Definition;
    use reconcile_core::registry::Registry;
    use reconcile_store::store::Store;
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tokio::net::{UnixListener, UnixStream};
    use tokio_stream::StreamExt as _;
    use tonic::codegen::Service;
    use tonic::transport::Endpoint;

    use super::proto::reconcile_service_client::ReconcileServiceClient;
    use super::proto::{
        ApplyResourcesRequest, DeleteResourceRequest, GetCatalogRequest, GetResourceRequest,
        ListResourcesRequest, ResourceKey, WatchResourcesRequest,
    };

    const API: &str = "example.test/v1";
    const CONNECT_TARGET: &str = "http://[::]:50051";
    const TIMEOUT: Duration = Duration::from_secs(5);

    #[derive(Clone)]
    struct UnixConnector {
        path: PathBuf,
    }

    impl Service<Uri> for UnixConnector {
        type Response = TokioIo<UnixStream>;
        type Error = IoError;
        type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

        fn poll_ready(&mut self, _cx: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, _uri: Uri) -> Self::Future {
            Box::pin(connect(self.path.clone()))
        }
    }

    struct Observed {
        catalog_json: String,
        created: Vec<ResourceKey>,
        listed: Vec<String>,
        fetched_json: String,
        deleted: Option<ResourceKey>,
        event_json: String,
    }

    async fn connect(path: PathBuf) -> Result<TokioIo<UnixStream>, IoError> {
        let stream = UnixStream::connect(path).await?;

        Ok(TokioIo::new(stream))
    }

    async fn exchange(connector: UnixConnector, endpoint: &Endpoint) -> Observed {
        let channel = endpoint.connect_with_connector(connector).await.unwrap();
        let mut client = ReconcileServiceClient::new(channel);

        let catalog = client
            .get_catalog(GetCatalogRequest {})
            .await
            .unwrap()
            .into_inner();
        let applied = client
            .apply_resources(ApplyResourcesRequest { body: body() })
            .await
            .unwrap()
            .into_inner();
        let pages = client
            .list_resources(ListResourcesRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
            })
            .await
            .unwrap()
            .into_inner()
            .collect::<Vec<_>>()
            .await;
        let listed = pages
            .into_iter()
            .flat_map(|page| page.unwrap().resources_json)
            .collect();
        let fetched = client
            .get_resource(GetResourceRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
                name: String::from("one"),
                columns: false,
            })
            .await
            .unwrap()
            .into_inner();
        let mut events = client
            .watch_resources(WatchResourcesRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
                from: 0,
            })
            .await
            .unwrap()
            .into_inner();
        let event = events.next().await.unwrap().unwrap();
        drop(events);
        let deleted = client
            .delete_resource(DeleteResourceRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
                name: String::from("one"),
            })
            .await
            .unwrap()
            .into_inner();

        Observed {
            catalog_json: catalog.catalog_json,
            created: applied.created,
            listed,
            fetched_json: fetched.resource_json,
            deleted: deleted.key,
            event_json: event.line_json,
        }
    }

    fn test_api() -> Api {
        let definition = json!({
            "api_version": API,
            "kind": "Widget",
            "plural": "widgets",
            "singular": "widget",
            "short_names": ["wd"],
            "status": false,
            "cardinality": "many",
            "spec_schema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["value"],
                "properties": {"value": {"type": "string", "default": "on"}}
            },
            "print_columns": [{"name": "Value", "path": "spec.value"}]
        });
        let definitions = vec![Definition::parse(&definition).unwrap()];
        let registry = Registry::from_definitions(definitions).unwrap();

        Api::new(Store::new(registry), Arc::new(NoPersistence))
    }

    fn body() -> Vec<u8> {
        format!("api_version = \"{API}\"\n\n[[widgets]]\nname = \"one\"\nvalue = \"on\"\n")
            .into_bytes()
    }

    #[tokio::test]
    async fn roundtrips_the_reconcile_service_over_a_unix_socket() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let socket = directory.path().join("reconciled-grpc.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let task = tokio::spawn(serve(listener, Arc::new(test_api())));
        let connector = UnixConnector { path: socket };
        let endpoint = Endpoint::try_from(CONNECT_TARGET).unwrap();

        // ACT
        let result = tokio::time::timeout(TIMEOUT, exchange(connector, &endpoint)).await;

        // ASSERT
        task.abort();
        let observed = result.expect("gRPC roundtrip timed out");
        let catalog: Value = serde_json::from_str(&observed.catalog_json).unwrap();
        assert_eq!(catalog["kinds"][0]["kind"], json!("Widget"));
        assert_eq!(catalog["kinds"][0]["plural"], json!("widgets"));
        assert_eq!(observed.created.len(), 1);
        assert_eq!(observed.created[0].api_version, API);
        assert_eq!(observed.created[0].kind, "Widget");
        assert_eq!(observed.created[0].name, "one");
        let listed: Vec<Value> = observed
            .listed
            .iter()
            .map(|resource| serde_json::from_str(resource).unwrap())
            .collect();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["name"], json!("one"));
        assert_eq!(listed[0]["columns"][0]["name"], json!("Value"));
        assert_eq!(listed[0]["columns"][0]["value"], json!("on"));
        let fetched: Value = serde_json::from_str(&observed.fetched_json).unwrap();
        assert_eq!(fetched["spec"]["value"], json!("on"));
        assert!(fetched.get("columns").is_none());
        let deleted = observed.deleted.unwrap();
        assert_eq!(deleted.api_version, API);
        assert_eq!(deleted.name, "one");
        assert!(observed.event_json.contains("\"added\""));
        assert!(observed.event_json.contains("\"one\""));
    }
}
