//! Reconcile service implementation delegating directly to the resource API.

use alloc::sync::Arc;

use reconcile_api::api::Api;
use reconcile_api::types::Precondition;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use super::{error, keys, list, watch};
use crate::proto::reconcile::reconcile_service_server::ReconcileService;
use crate::proto::reconcile::{
    ApplyResourcesRequest, ApplyResourcesResponse, DeleteResourceRequest, DeleteResourceResponse,
    GetCatalogRequest, GetCatalogResponse, GetResourceRequest, GetResourceResponse,
    ListResourcesRequest, ListResourcesResponse, WatchResourcesRequest, WatchResourcesResponse,
};

const TOML_MEDIA_TYPE: &str = "application/toml";
const LIST_CHANNEL_CAPACITY: usize = 4;

pub(crate) struct GrpcService {
    api: Arc<Api>,
}

impl GrpcService {
    pub(crate) const fn new(api: Arc<Api>) -> Self {
        Self { api }
    }
}

#[tonic::async_trait]
impl ReconcileService for GrpcService {
    type ListResourcesStream = ReceiverStream<Result<ListResourcesResponse, Status>>;
    type WatchResourcesStream = ReceiverStream<Result<WatchResourcesResponse, Status>>;

    async fn get_catalog(
        &self,
        _request: Request<GetCatalogRequest>,
    ) -> Result<Response<GetCatalogResponse>, Status> {
        let catalog_json = self.api.catalog().to_string();

        Ok(Response::new(GetCatalogResponse { catalog_json }))
    }

    async fn get_resource(
        &self,
        request: Request<GetResourceRequest>,
    ) -> Result<Response<GetResourceResponse>, Status> {
        let request = request.into_inner();
        let value = self
            .api
            .get(
                &request.api_version,
                &request.collection,
                &request.name,
                request.columns,
            )
            .map_err(|error| error::map(&error))?;

        Ok(Response::new(GetResourceResponse {
            resource_json: value.to_string(),
        }))
    }

    async fn list_resources(
        &self,
        request: Request<ListResourcesRequest>,
    ) -> Result<Response<Self::ListResourcesStream>, Status> {
        let (sender, receiver) = mpsc::channel(LIST_CHANNEL_CAPACITY);
        tokio::spawn(list::drive(
            Arc::clone(&self.api),
            request.into_inner(),
            sender,
        ));

        Ok(Response::new(ReceiverStream::new(receiver)))
    }

    async fn watch_resources(
        &self,
        request: Request<WatchResourcesRequest>,
    ) -> Result<Response<Self::WatchResourcesStream>, Status> {
        let request = request.into_inner();
        let feed = self
            .api
            .watch(
                &request.api_version,
                &request.collection,
                reconcile_core::meta::ResourceVersion::new(request.from),
            )
            .map_err(|error| error::map(&error))?;
        let receiver = watch::start(feed, self.api.watch_policy());

        Ok(Response::new(ReceiverStream::new(receiver)))
    }

    async fn apply_resources(
        &self,
        request: Request<ApplyResourcesRequest>,
    ) -> Result<Response<ApplyResourcesResponse>, Status> {
        let request = request.into_inner();
        let value = self
            .api
            .apply(Some(TOML_MEDIA_TYPE), &request.body)
            .map_err(|error| error::map(&error))?;

        Ok(Response::new(keys::apply_response(&value)?))
    }

    async fn delete_resource(
        &self,
        request: Request<DeleteResourceRequest>,
    ) -> Result<Response<DeleteResourceResponse>, Status> {
        let request = request.into_inner();
        let value = self
            .api
            .delete(
                &request.api_version,
                &request.collection,
                &request.name,
                Precondition::default(),
            )
            .map_err(|error| error::map(&error))?;

        Ok(Response::new(keys::delete_response(&value)?))
    }
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;

    use reconcile_api::api::Api;
    use reconcile_api::types::NoPersistence;
    use reconcile_core::definition::Definition;
    use reconcile_core::registry::Registry;
    use reconcile_store::store::Store;
    use serde_json::{Value, json};
    use tokio_stream::StreamExt as _;
    use tonic::{Request, Status};

    use super::GrpcService;
    use crate::proto::reconcile::reconcile_service_server::ReconcileService as _;
    use crate::proto::reconcile::{
        ApplyResourcesRequest, DeleteResourceRequest, GetCatalogRequest, GetResourceRequest,
        ListResourcesRequest, ListResourcesResponse, WatchResourcesRequest,
    };

    const API: &str = "example.test/v1";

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

    fn body(names: &[&str]) -> Vec<u8> {
        use core::fmt::Write as _;

        let mut text = format!("api_version = \"{API}\"\n");
        for name in names {
            let _written = write!(text, "\n[[widgets]]\nname = \"{name}\"\nvalue = \"on\"\n");
        }

        text.into_bytes()
    }

    fn service(api: Api) -> GrpcService {
        GrpcService::new(Arc::new(api))
    }

    async fn collect_pages<S>(mut stream: S) -> Vec<ListResourcesResponse>
    where
        S: tokio_stream::Stream<Item = Result<ListResourcesResponse, Status>> + Unpin,
    {
        let mut pages = Vec::new();
        while let Some(page) = stream.next().await {
            pages.push(page.unwrap());
        }

        pages
    }

    fn resource_name(text: &str) -> String {
        serde_json::from_str::<Value>(text).unwrap()["name"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn apply(service: &GrpcService, names: &[&str]) -> Value {
        let request = ApplyResourcesRequest { body: body(names) };
        let response = service
            .apply_resources(Request::new(request))
            .await
            .unwrap()
            .into_inner();

        json!({
            "created": response.created.iter().map(|key| key.name.clone()).collect::<Vec<_>>(),
            "resource_version": response.resource_version
        })
    }

    #[tokio::test]
    async fn get_catalog_returns_parsed_catalog_json() {
        // ARRANGE
        let service = service(test_api());

        // ACT
        let response = service
            .get_catalog(Request::new(GetCatalogRequest {}))
            .await
            .unwrap()
            .into_inner();
        let catalog: Value = serde_json::from_str(&response.catalog_json).unwrap();

        // ASSERT
        assert_eq!(catalog["kinds"][0]["kind"], json!("Widget"));
        assert_eq!(catalog["kinds"][0]["plural"], json!("widgets"));
        assert_eq!(catalog["kinds"][0]["print_columns"], json!(["Value"]));
    }

    #[tokio::test]
    async fn get_resource_controls_print_columns() {
        // ARRANGE
        let api = test_api();
        let service = service(api);
        let applied = apply(&service, &["one"]).await;
        assert_eq!(applied["created"], json!(["one"]));

        // ACT
        let with_columns = service
            .get_resource(Request::new(GetResourceRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
                name: String::from("one"),
                columns: true,
            }))
            .await
            .unwrap()
            .into_inner();
        let without_columns = service
            .get_resource(Request::new(GetResourceRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
                name: String::from("one"),
                columns: false,
            }))
            .await
            .unwrap()
            .into_inner();

        // ASSERT
        let with_columns: Value = serde_json::from_str(&with_columns.resource_json).unwrap();
        let without_columns: Value = serde_json::from_str(&without_columns.resource_json).unwrap();
        assert_eq!(with_columns["columns"][0]["name"], json!("Value"));
        assert_eq!(with_columns["columns"][0]["value"], json!("on"));
        assert!(without_columns.get("columns").is_none());
        assert_eq!(without_columns["spec"]["value"], json!("on"));
    }

    #[tokio::test]
    async fn list_resources_streams_pages_in_order() {
        // ARRANGE
        let names = (0..101_usize)
            .map(|index| format!("w{index:03}"))
            .collect::<Vec<_>>();
        let borrowed = names.iter().map(String::as_str).collect::<Vec<_>>();
        let service = service(test_api());
        let applied = apply(&service, &borrowed).await;
        assert_eq!(applied["resource_version"], json!(101_u64));

        // ACT
        let stream = service
            .list_resources(Request::new(ListResourcesRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
            }))
            .await
            .unwrap()
            .into_inner();
        let pages = collect_pages(stream).await;

        // ASSERT
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].resources_json.len(), 100);
        assert_eq!(pages[1].resources_json.len(), 1);
        let listed = pages
            .iter()
            .flat_map(|page| page.resources_json.iter())
            .map(|text| resource_name(text))
            .collect::<Vec<_>>();
        assert_eq!(listed, names);
        assert!(pages[0].resources_json[0].contains("\"columns\""));
        assert!(pages.iter().all(|page| page.resource_version == 101));
    }

    #[tokio::test]
    async fn apply_resources_maps_created_keys_in_order() {
        // ARRANGE
        let service = service(test_api());
        let request = ApplyResourcesRequest {
            body: body(&["a", "b"]),
        };

        // ACT
        let response = service
            .apply_resources(Request::new(request))
            .await
            .unwrap()
            .into_inner();

        // ASSERT
        assert_eq!(response.created.len(), 2);
        assert_eq!(response.created[0].api_version, API);
        assert_eq!(response.created[0].kind, "Widget");
        assert_eq!(response.created[0].name, "a");
        assert_eq!(response.created[1].name, "b");
        assert_eq!(response.updated.len(), 0);
        assert_eq!(response.deleted.len(), 0);
        assert_eq!(response.resource_version, 2);
    }

    #[tokio::test]
    async fn delete_resource_returns_the_identity() {
        // ARRANGE
        let service = service(test_api());
        let _applied = apply(&service, &["one"]).await;

        // ACT
        let response = service
            .delete_resource(Request::new(DeleteResourceRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
                name: String::from("one"),
            }))
            .await
            .unwrap()
            .into_inner();

        // ASSERT
        let key = response.key.unwrap();
        assert_eq!(key.api_version, API);
        assert_eq!(key.kind, "Widget");
        assert_eq!(key.name, "one");
    }

    #[tokio::test]
    async fn watch_resources_maps_open_failures_to_status() {
        // ARRANGE
        let service = service(test_api());
        let request = WatchResourcesRequest {
            api_version: String::from(API),
            collection: String::from("widgets"),
            from: 100,
        };

        // ACT
        let result = service.watch_resources(Request::new(request)).await;

        // ASSERT
        let status = result.unwrap_err();
        assert_eq!(status.code(), tonic::Code::OutOfRange);
        assert!(
            status
                .message()
                .contains("watch history is no longer available")
        );
    }

    #[tokio::test]
    async fn watch_resources_streams_replayed_events() {
        // ARRANGE
        let service = service(test_api());
        let applied = apply(&service, &["one"]).await;

        // ACT
        let mut stream = service
            .watch_resources(Request::new(WatchResourcesRequest {
                api_version: String::from(API),
                collection: String::from("widgets"),
                from: 0,
            }))
            .await
            .unwrap()
            .into_inner();
        let added = tokio::time::timeout(core::time::Duration::from_secs(2), stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();

        // ASSERT
        assert_eq!(applied["created"], json!(["one"]));
        assert!(added.line_json.contains("\"added\""));
        assert!(added.line_json.contains("\"one\""));
    }
}
