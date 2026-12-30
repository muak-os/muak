//! Transport-neutral resource operations.

mod paging;
mod read;
mod stream;
mod write;

use serde_json::Value;

use crate::catalog::{Catalog, ResolvedKind};
use crate::error::ClientError;
use crate::wire::events::WatchEvent;
use crate::wire::identity::{Precondition, ResourceKey};
use crate::wire::object::Resource;
use crate::wire::response::{ApplyResult, ListPage, ListSnapshot};
use crate::{ResourceClient, WatchLines, path};

/// Path components identifying one resource kind and resource name.
pub type Target<'a> = path::Target<'a>;

/// Fetches and parses the API catalog.
///
/// # Errors
///
/// Returns [`ClientError`] when the transport fails or the catalog payload is malformed.
pub async fn catalog<C: ResourceClient>(client: &mut C) -> Result<Catalog, ClientError<C::Error>> {
    read::catalog(client).await
}

/// Resolves exact `(api_version, kind)` through a fresh catalog fetch.
///
/// # Errors
///
/// Returns [`ClientError`] when the catalog fetch fails or the kind is unknown.
pub async fn resolve_kind<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    kind: &str,
) -> Result<ResolvedKind, ClientError<C::Error>> {
    read::resolve_kind(client, api_version, kind).await
}

/// Resolves a plural, singular, or short collection alias through a fresh catalog fetch.
///
/// # Errors
///
/// Returns [`ClientError`] when the catalog fetch fails or the alias is unknown.
pub async fn resolve_alias<C: ResourceClient>(
    client: &mut C,
    alias: &str,
) -> Result<ResolvedKind, ClientError<C::Error>> {
    read::resolve_alias(client, alias).await
}

/// Fetches and parses one resource.
///
/// # Errors
///
/// Returns [`ClientError`] when the request fails or the resource payload is malformed.
pub async fn get_resource<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    columns: bool,
) -> Result<Resource, ClientError<C::Error>> {
    read::get_resource(client, target, columns).await
}

/// Fetches and parses one resource by API version, collection name, and resource name.
///
/// # Errors
///
/// Returns [`ClientError`] when the request fails or the resource payload is malformed.
pub async fn get_in<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    collection: &str,
    name: &str,
    columns: bool,
) -> Result<Resource, ClientError<C::Error>> {
    read::get_in(client, api_version, collection, name, columns).await
}

/// Requests one parsed list page with an explicit limit and optional continue token.
///
/// # Errors
///
/// Returns [`ClientError`] when the request fails or the list payload is malformed.
pub async fn list_page<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    collection: &str,
    limit: usize,
    columns: bool,
    continue_token: Option<&str>,
) -> Result<ListPage, ClientError<C::Error>> {
    paging::list_page(
        client,
        api_version,
        collection,
        limit,
        columns,
        continue_token,
    )
    .await
}

/// Pages through every list page and returns one keyed snapshot.
///
/// # Errors
///
/// Returns [`ClientError`] when any page request fails, a page is malformed, or pagination
/// repeats a continue token.
pub async fn list_all<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    collection: &str,
    columns: bool,
) -> Result<ListSnapshot, ClientError<C::Error>> {
    paging::list_all(client, api_version, collection, columns).await
}

/// Posts an apply body and returns the parsed change lists.
///
/// # Errors
///
/// Returns [`ClientError`] when the request fails or the apply response is malformed.
pub async fn apply<C: ResourceClient>(
    client: &mut C,
    body: &[u8],
) -> Result<ApplyResult, ClientError<C::Error>> {
    write::apply(client, body).await
}

/// Deletes a resource with optional preconditions and returns the deleted resource key.
///
/// # Errors
///
/// Returns [`ClientError`] when the request fails or the delete response is malformed.
pub async fn delete<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    pins: Option<Precondition>,
) -> Result<ResourceKey, ClientError<C::Error>> {
    write::delete(client, target, pins).await
}

/// Replaces full resource status and returns the new resource version.
///
/// # Errors
///
/// Returns [`ClientError`] when the request fails or the response version is malformed.
pub async fn update_status<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    pins: Precondition,
    observed_generation: u64,
    status: &Value,
) -> Result<u64, ClientError<C::Error>> {
    write::update_status(client, target, pins, observed_generation, status).await
}

/// Replaces resource finalizers and returns the new resource version.
///
/// # Errors
///
/// Returns [`ClientError`] when the request fails or the response version is malformed.
pub async fn update_finalizers<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    pins: Precondition,
    finalizers: &[String],
) -> Result<u64, ClientError<C::Error>> {
    write::update_finalizers(client, target, pins, finalizers).await
}

/// Opens a watch stream for a target from a resource version cursor.
///
/// The target name is ignored because watch streams are collection-scoped.
///
/// # Errors
///
/// Returns [`ClientError`] when the watch request fails.
pub async fn watch<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    from: u64,
) -> Result<C::Watch, ClientError<C::Error>> {
    stream::watch(client, target, from).await
}

/// Reads and parses the next non-empty watch event, returning `None` at end of stream.
///
/// # Errors
///
/// Returns [`ClientError`] when the stream fails, a line is not valid JSON, or the event shape is
/// invalid.
pub async fn next_watch_event<W: WatchLines>(
    lines: &mut W,
) -> Result<Option<WatchEvent>, ClientError<W::Error>> {
    stream::next_watch_event(lines).await
}

#[cfg(test)]
mod tests {
    use alloc::collections::VecDeque;
    use core::fmt;
    use core::future::{Future, ready};

    use serde_json::{Value, json};

    use super::{
        Target, apply, catalog, delete, get_in, get_resource, list_all, list_page,
        next_watch_event, resolve_alias, resolve_kind, update_finalizers, update_status, watch,
    };
    use crate::error::{ClientError, ResolveError, WireError};
    use crate::wire::events::WatchEvent;
    use crate::wire::identity::{Precondition, ResourceKey};
    use crate::wire::object::Resource;
    use crate::wire::response::ApplyResult;
    use crate::{ResourceClient, WatchLines};

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct FakeError(String);

    impl FakeError {
        fn new(message: &str) -> Self {
            Self(message.to_owned())
        }
    }

    impl fmt::Display for FakeError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl core::error::Error for FakeError {}

    type FakeResult = Result<Value, FakeError>;

    #[derive(Default)]
    struct FakeClient {
        catalog: Option<FakeResult>,
        get: Option<FakeResult>,
        pages: VecDeque<FakeResult>,
        apply: Option<FakeResult>,
        delete: Option<FakeResult>,
        status: Option<FakeResult>,
        finalizers: Option<FakeResult>,
        watch_error: Option<FakeError>,
        watch_lines: VecDeque<Result<Option<String>, FakeError>>,
    }

    impl FakeClient {
        fn watch_result(&mut self) -> Result<FakeWatch, FakeError> {
            match self.watch_error.take() {
                Some(error) => Err(error),
                None => Ok(FakeWatch {
                    lines: core::mem::take(&mut self.watch_lines),
                }),
            }
        }
    }

    #[derive(Debug)]
    struct FakeWatch {
        lines: VecDeque<Result<Option<String>, FakeError>>,
    }

    impl WatchLines for FakeWatch {
        type Error = FakeError;

        fn next_line(
            &mut self,
        ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send {
            ready(self.lines.pop_front().unwrap_or(Ok(None)))
        }
    }

    impl ResourceClient for FakeClient {
        type Error = FakeError;
        type Watch = FakeWatch;

        fn catalog(&mut self) -> impl Future<Output = Result<Value, Self::Error>> + Send {
            ready(self.catalog.take().unwrap_or(Ok(Value::Null)))
        }

        fn get_resource(
            &mut self,
            _target: Target<'_>,
            _columns: bool,
        ) -> impl Future<Output = Result<Value, Self::Error>> + Send {
            ready(self.get.take().unwrap_or(Ok(Value::Null)))
        }

        fn list_page(
            &mut self,
            _api_version: &str,
            _collection: &str,
            _limit: usize,
            _columns: bool,
            _continue_token: Option<&str>,
        ) -> impl Future<Output = Result<Value, Self::Error>> + Send {
            ready(self.pages.pop_front().unwrap_or(Ok(Value::Null)))
        }

        fn apply(
            &mut self,
            _body: &[u8],
        ) -> impl Future<Output = Result<Value, Self::Error>> + Send {
            ready(self.apply.take().unwrap_or(Ok(Value::Null)))
        }

        fn delete_resource(
            &mut self,
            _target: Target<'_>,
            _pins: Option<Precondition>,
        ) -> impl Future<Output = Result<Value, Self::Error>> + Send {
            ready(self.delete.take().unwrap_or(Ok(Value::Null)))
        }

        fn watch(
            &mut self,
            _target: Target<'_>,
            _from: u64,
        ) -> impl Future<Output = Result<Self::Watch, Self::Error>> + Send {
            ready(self.watch_result())
        }

        fn update_status(
            &mut self,
            _target: Target<'_>,
            _pins: Precondition,
            _observed_generation: u64,
            _status: &Value,
        ) -> impl Future<Output = Result<Value, Self::Error>> + Send {
            ready(self.status.take().unwrap_or(Ok(Value::Null)))
        }

        fn update_finalizers(
            &mut self,
            _target: Target<'_>,
            _pins: Precondition,
            _finalizers: &[String],
        ) -> impl Future<Output = Result<Value, Self::Error>> + Send {
            ready(self.finalizers.take().unwrap_or(Ok(Value::Null)))
        }
    }

    fn resource_value(name: &str) -> Value {
        json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": name,
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {}
        })
    }

    fn page(items: &[Value], resource_version: u64, token: Option<&str>) -> Value {
        let mut value = json!({
            "items": items,
            "resource_version": resource_version,
        });
        if let Some(token) = token {
            value["continue"] = json!(token);
        }
        value
    }

    fn catalog_value() -> Value {
        json!({
            "kinds": [
                {
                    "api_version": "example.test/v1",
                    "kind": "Widget",
                    "plural": "widgets",
                    "singular": "widget",
                    "short_names": ["wd"],
                    "status": true,
                    "conditions": true,
                    "cardinality": "many",
                    "print_columns": ["Ready"]
                },
                {
                    "api_version": "other.test/v1",
                    "kind": "Gadget",
                    "plural": "gadgets",
                    "singular": "gadget",
                    "short_names": [],
                    "status": false,
                    "conditions": false,
                    "cardinality": "single",
                    "print_columns": []
                }
            ]
        })
    }

    fn key(name: &str) -> ResourceKey {
        ResourceKey {
            api_version: String::from("example.test/v1"),
            kind: String::from("Widget"),
            name: name.to_owned(),
        }
    }

    fn precondition() -> Precondition {
        Precondition {
            uid: 1,
            resource_version: 2,
        }
    }

    #[tokio::test]
    async fn catalog_parses_kinds() {
        // ARRANGE
        let mut client = FakeClient {
            catalog: Some(Ok(catalog_value())),
            ..FakeClient::default()
        };

        // ACT
        let catalog = catalog(&mut client).await.unwrap();

        // ASSERT
        assert_eq!(catalog.kinds().len(), 2);
        assert_eq!(catalog.kinds()[0].kind, "Widget");
    }

    #[tokio::test]
    async fn resolve_kind_and_alias_resolve_catalog_entries() {
        // ARRANGE
        let mut kind_client = FakeClient {
            catalog: Some(Ok(catalog_value())),
            ..FakeClient::default()
        };
        let mut alias_client = FakeClient {
            catalog: Some(Ok(catalog_value())),
            ..FakeClient::default()
        };

        // ACT
        let kind = resolve_kind(&mut kind_client, "example.test/v1", "Widget")
            .await
            .unwrap();
        let alias = resolve_alias(&mut alias_client, "wd").await.unwrap();

        // ASSERT
        assert_eq!(kind.plural, "widgets");
        assert_eq!(kind.kind, "Widget");
        assert_eq!(alias.api_version, "example.test/v1");
        assert_eq!(alias.kind, "Widget");
    }

    #[tokio::test]
    async fn resolve_kind_and_alias_reject_unknown_names() {
        // ARRANGE
        let mut kind_client = FakeClient {
            catalog: Some(Ok(catalog_value())),
            ..FakeClient::default()
        };
        let mut alias_client = FakeClient {
            catalog: Some(Ok(catalog_value())),
            ..FakeClient::default()
        };

        // ACT
        let kind_error = resolve_kind(&mut kind_client, "example.test/v1", "Missing")
            .await
            .unwrap_err();
        let alias_error = resolve_alias(&mut alias_client, "missing")
            .await
            .unwrap_err();

        // ASSERT
        assert!(matches!(
            kind_error,
            ClientError::Wire(WireError::Resolve(ResolveError::UnknownKind { .. }))
        ));
        assert!(matches!(
            alias_error,
            ClientError::Wire(WireError::Resolve(ResolveError::UnknownAlias(ref alias)))
                if alias == "missing"
        ));
        assert_eq!(alias_error.to_string(), "unknown resource 'missing'");
    }

    #[tokio::test]
    async fn get_resource_and_get_in_parse_resources() {
        // ARRANGE
        let mut target_client = FakeClient {
            get: Some(Ok(resource_value("one"))),
            ..FakeClient::default()
        };
        let mut inline_client = FakeClient {
            get: Some(Ok(resource_value("two"))),
            ..FakeClient::default()
        };

        // ACT
        let target = get_resource(
            &mut target_client,
            Target::new("example.test/v1", "widgets", "one"),
            true,
        )
        .await
        .unwrap();
        let inline = get_in(
            &mut inline_client,
            "example.test/v1",
            "widgets",
            "two",
            false,
        )
        .await
        .unwrap();

        // ASSERT
        assert_eq!(target.name(), "one");
        assert_eq!(inline.name(), "two");
    }

    #[tokio::test]
    async fn list_page_parses_items_version_and_token() {
        // ARRANGE
        let mut client = FakeClient {
            pages: VecDeque::from([Ok(page(&[resource_value("a")], 4, Some("next")))]),
            ..FakeClient::default()
        };

        // ACT
        let page = list_page(&mut client, "example.test/v1", "widgets", 10, true, None)
            .await
            .unwrap();

        // ASSERT
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name(), "a");
        assert_eq!(page.resource_version, 4);
        assert_eq!(page.continue_token.as_deref(), Some("next"));
    }

    #[tokio::test]
    async fn list_all_accumulates_snapshot_with_minimum_version() {
        // ARRANGE
        let mut client = FakeClient {
            pages: VecDeque::from([
                Ok(page(&[resource_value("a")], 5, Some("next"))),
                Ok(page(&[resource_value("b")], 3, None)),
            ]),
            ..FakeClient::default()
        };

        // ACT
        let snapshot = list_all(&mut client, "example.test/v1", "widgets", false)
            .await
            .unwrap();

        // ASSERT
        assert_eq!(snapshot.resource_version, 3);
        assert_eq!(snapshot.items.len(), 2);
        assert_eq!(
            snapshot
                .into_resources()
                .iter()
                .map(Resource::name)
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
    }

    #[tokio::test]
    async fn list_all_rejects_repeated_and_cycling_tokens() {
        // ARRANGE
        let mut repeated = FakeClient {
            pages: VecDeque::from([
                Ok(page(&[resource_value("a")], 1, Some("same"))),
                Ok(page(&[], 1, Some("same"))),
            ]),
            ..FakeClient::default()
        };
        let mut cycling = FakeClient {
            pages: VecDeque::from([
                Ok(page(&[resource_value("a")], 1, Some("a"))),
                Ok(page(&[resource_value("b")], 1, Some("b"))),
                Ok(page(&[resource_value("c")], 1, Some("a"))),
            ]),
            ..FakeClient::default()
        };

        // ACT
        let repeated_error = list_all(&mut repeated, "example.test/v1", "widgets", false)
            .await
            .unwrap_err();
        let cycling_error = list_all(&mut cycling, "example.test/v1", "widgets", false)
            .await
            .unwrap_err();

        // ASSERT
        assert!(matches!(
            repeated_error,
            ClientError::Decode(ref message) if message.contains("repeated continue token")
        ));
        assert!(matches!(
            cycling_error,
            ClientError::Decode(ref message) if message.contains("repeated continue token")
        ));
    }

    #[tokio::test]
    async fn apply_parses_change_lists() {
        // ARRANGE
        let response = json!({
            "created": [{"api_version": "example.test/v1", "kind": "Widget", "name": "a"}],
            "updated": [{"api_version": "example.test/v1", "kind": "Gadget", "name": "b"}],
            "deleted": [{"api_version": "example.test/v1", "kind": "Widget", "name": "c"}],
            "resource_version": 9_u64,
        });
        let mut client = FakeClient {
            apply: Some(Ok(response)),
            ..FakeClient::default()
        };

        // ACT
        let result = apply(&mut client, b"spec = 1").await.unwrap();

        // ASSERT
        assert_eq!(
            result,
            ApplyResult {
                created: vec![key("a")],
                updated: vec![ResourceKey {
                    api_version: String::from("example.test/v1"),
                    kind: String::from("Gadget"),
                    name: String::from("b"),
                }],
                deleted: vec![key("c")],
                resource_version: 9,
            }
        );
    }

    #[tokio::test]
    async fn delete_parses_returned_resource_key() {
        // ARRANGE
        let response = json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": "gone",
            "resource_version": 9_u64,
        });
        let mut client = FakeClient {
            delete: Some(Ok(response)),
            ..FakeClient::default()
        };

        // ACT
        let deleted = delete(
            &mut client,
            Target::new("example.test/v1", "widgets", "gone"),
            Some(precondition()),
        )
        .await
        .unwrap();

        // ASSERT
        assert_eq!(deleted, key("gone"));
    }

    #[tokio::test]
    async fn status_and_finalizer_updates_parse_resource_version() {
        // ARRANGE
        let mut status_client = FakeClient {
            status: Some(Ok(json!({"resource_version": 7_u64}))),
            ..FakeClient::default()
        };
        let mut finalizer_client = FakeClient {
            finalizers: Some(Ok(json!({"resource_version": 8_u64}))),
            ..FakeClient::default()
        };

        // ACT
        let status_version = update_status(
            &mut status_client,
            Target::new("example.test/v1", "widgets", "one"),
            precondition(),
            3,
            &json!({"ready": true}),
        )
        .await
        .unwrap();
        let finalizer_version = update_finalizers(
            &mut finalizer_client,
            Target::new("example.test/v1", "widgets", "one"),
            precondition(),
            &[String::from("f.test/a")],
        )
        .await
        .unwrap();

        // ASSERT
        assert_eq!(status_version, 7);
        assert_eq!(finalizer_version, 8);
    }

    #[tokio::test]
    async fn watch_skips_blank_lines_and_decodes_events_until_eof() {
        // ARRANGE
        let added = json!({"type": "added", "resource": resource_value("a")}).to_string();
        let bookmark = json!({"type": "bookmark", "resource_version": 9_u64}).to_string();
        let mut client = FakeClient {
            watch_lines: VecDeque::from([
                Ok(Some(String::new())),
                Ok(Some(added)),
                Ok(Some(String::from("   "))),
                Ok(Some(bookmark)),
                Ok(Some(String::new())),
                Ok(None),
            ]),
            ..FakeClient::default()
        };

        // ACT
        let mut lines = watch(
            &mut client,
            Target::new("example.test/v1", "widgets", "ignored"),
            12,
        )
        .await
        .unwrap();
        let first = next_watch_event(&mut lines).await.unwrap();
        let second = next_watch_event(&mut lines).await.unwrap();
        let end = next_watch_event(&mut lines).await.unwrap();

        // ASSERT
        assert_eq!(
            first,
            Some(WatchEvent::Added(
                Resource::parse(resource_value("a")).unwrap()
            ))
        );
        assert_eq!(
            second,
            Some(WatchEvent::Bookmark {
                resource_version: 9
            })
        );
        assert_eq!(end, None);
    }

    #[tokio::test]
    async fn next_watch_event_reports_transport_and_decode_errors() {
        // ARRANGE
        let mut transport = FakeWatch {
            lines: VecDeque::from([Err(FakeError::new("stream failed"))]),
        };
        let mut malformed = FakeWatch {
            lines: VecDeque::from([Ok(Some(String::from("not json")))]),
        };
        let mut unknown_event = FakeWatch {
            lines: VecDeque::from([Ok(Some(String::from(r#"{"type":"gone"}"#)))]),
        };

        // ACT
        let transport_error = next_watch_event(&mut transport).await.unwrap_err();
        let decode_error = next_watch_event(&mut malformed).await.unwrap_err();
        let wire_error = next_watch_event(&mut unknown_event).await.unwrap_err();

        // ASSERT
        assert!(matches!(transport_error, ClientError::Transport(_)));
        assert_eq!(
            transport_error.to_string(),
            "transport error: stream failed"
        );
        assert!(matches!(decode_error, ClientError::Decode(_)));
        assert!(matches!(
            wire_error,
            ClientError::Wire(WireError::Decode(_))
        ));
    }

    #[tokio::test]
    async fn operations_wrap_transport_errors() {
        // ARRANGE
        let mut client = FakeClient {
            catalog: Some(Err(FakeError::new("link down"))),
            watch_error: Some(FakeError::new("watch down")),
            ..FakeClient::default()
        };

        // ACT
        let catalog_error = catalog(&mut client).await.unwrap_err();
        let watch_error = watch(
            &mut client,
            Target::new("example.test/v1", "widgets", "ignored"),
            1,
        )
        .await
        .unwrap_err();

        // ASSERT
        assert!(matches!(catalog_error, ClientError::Transport(_)));
        assert_eq!(catalog_error.to_string(), "transport error: link down");
        assert!(matches!(watch_error, ClientError::Transport(_)));
        assert_eq!(watch_error.to_string(), "transport error: watch down");
    }
}
