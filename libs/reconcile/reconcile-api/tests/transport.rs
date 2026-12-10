//! Unix socket transport and client integration tests.

#[cfg(test)]
pub mod common;

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::sync::Arc;
    use core::time::Duration;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use http_body_util::{BodyExt as _, Full};
    use hyper::body::Bytes;
    use hyper::client::conn::http2;
    use hyper::{Method, Request, StatusCode};
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use reconcile_api::remote::{Client, ClientError};
    use reconcile_api::server::serve;
    use reconcile_api::transport::{Api, Now};
    use reconcile_api::wire::{
        ActionSummaryJson, ApiErrorJson, EffectSummaryJson, FinalizerJson, JournalOutcomeJson,
        JournalRecordJson, KeyJson, PreconditionJson, StatusUpdateJson, WatchEventJson,
    };
    use reconcile_core::key::DEFAULT_NAMESPACE;
    use reconcile_core::meta::Timestamp;
    use reconcile_store::in_memory::MemoryStore;
    use serde_json::json;
    use tempfile::TempDir;
    use tokio::net::UnixStream;
    use tokio::task::JoinHandle;
    use tokio::time::{sleep, timeout};

    use crate::common::{
        FINALIZER, FINALIZERS, KIND, SPECS, STATUSES, document_json, registry, service,
    };

    const WAIT: Duration = Duration::from_secs(5);

    struct Harness {
        _dir: TempDir,
        socket: PathBuf,
        client: Client,
        server: JoinHandle<()>,
    }

    impl Harness {
        async fn start() -> Self {
            let dir = TempDir::new().unwrap();
            let socket = dir.path().join("reconciled.sock");
            let now: Box<dyn Now> = Box::new(Timestamp::new(0));
            let api = Arc::new(Api::new(
                service(),
                registry(),
                &SPECS,
                &STATUSES,
                &FINALIZERS,
                now,
                Mutex::new(Vec::new()),
            ));
            let server = tokio::spawn(run_server(socket.clone(), api));
            let client = connect(&socket).await;

            Self {
                _dir: dir,
                socket,
                client,
                server,
            }
        }

        fn socket(&self) -> &Path {
            &self.socket
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            self.server.abort();
        }
    }

    fn journal_entry(name: &str) -> JournalRecordJson {
        JournalRecordJson {
            reconcile_id: 1,
            controller: "net".to_owned(),
            key: KeyJson {
                namespace: DEFAULT_NAMESPACE.as_str().to_owned(),
                kind: KIND.as_str().to_owned(),
                name: name.to_owned(),
            },
            generation: 1,
            observed_generation: 1,
            outcome: JournalOutcomeJson::Done,
            detail: None,
            duration_ms: 3,
            actions: vec![ActionSummaryJson {
                action: "add-finalizer".to_owned(),
                value: "muak.net/link".to_owned(),
            }],
            effects: vec![EffectSummaryJson {
                kind: "link".to_owned(),
            }],
        }
    }

    async fn record_journal_ids(client: &Client, last: u64) {
        for id in 0..=last {
            let mut entry = journal_entry("a");
            entry.reconcile_id = id;
            client.record_journal(&entry).await.unwrap();
        }
    }

    fn finalizer() -> FinalizerJson {
        FinalizerJson {
            finalizer: FINALIZER.to_owned(),
            precondition: PreconditionJson {
                uid: None,
                resource_version: None,
            },
        }
    }

    fn api(error: &ClientError) -> &ApiErrorJson {
        match *error {
            ClientError::Api(ref error) => error,
            ClientError::Http(_)
            | ClientError::Io(_)
            | ClientError::Json(_)
            | ClientError::Status(_) => panic!("unexpected error: {error}"),
        }
    }

    fn code(error: &ClientError) -> &str {
        match *error {
            ClientError::Api(ref error) => error.code.as_str(),
            ClientError::Http(_)
            | ClientError::Io(_)
            | ClientError::Json(_)
            | ClientError::Status(_) => panic!("unexpected error: {error}"),
        }
    }

    async fn run_server(socket: PathBuf, api: Arc<Api<MemoryStore>>) {
        let _outcome = serve(&socket, api).await;
    }

    async fn connect(socket: &Path) -> Client {
        for _attempt in 0_u32..100_u32 {
            match Client::connect(socket).await {
                Ok(client) => return client,
                Err(_error) => sleep(Duration::from_millis(10)).await,
            }
        }

        panic!("the server did not start");
    }

    async fn raw(socket: &Path, method: Method, path: &str, body: &[u8]) -> (StatusCode, Vec<u8>) {
        let stream = UnixStream::connect(socket).await.unwrap();
        let (mut sender, connection) = http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(async move {
            let _outcome = connection.await;
        });
        let request = Request::builder()
            .method(method)
            .uri(path)
            .body(Full::new(Bytes::copy_from_slice(body)))
            .unwrap();
        let response = sender.send_request(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();

        (status, bytes.to_vec())
    }

    #[tokio::test]
    async fn apply_get_and_list_round_trip_through_the_socket() {
        // ARRANGE
        let harness = Harness::start().await;
        let documents = [document_json("a", 1), document_json("b", 2)];

        // ACT
        let applied = harness.client.apply("tests", &documents).await.unwrap();
        let resource = harness.client.get("tests", "a").await.unwrap();
        let list = harness.client.list("tests").await.unwrap();

        // ASSERT
        assert_eq!(applied.created.len(), 2);
        assert_eq!(applied.resource_version, 2);
        assert_eq!(resource.name, "a");
        assert_eq!(resource.kind, KIND.as_str());
        assert_eq!(resource.namespace, "default");
        assert_eq!(resource.spec, json!({ "value": 1_u32 }));
        let names: Vec<&str> = list.iter().map(|resource| resource.name.as_str()).collect();
        assert_eq!(names, vec!["a", "b"]);
    }

    #[tokio::test]
    async fn an_encoded_name_round_trips_through_the_socket() {
        // ARRANGE
        let harness = Harness::start().await;
        let documents = [document_json("a b", 1)];

        // ACT
        harness.client.apply("tests", &documents).await.unwrap();
        let resource = harness.client.get("tests", "a b").await.unwrap();

        // ASSERT
        assert_eq!(resource.name, "a b");
    }

    #[tokio::test]
    async fn a_document_of_another_kind_is_invalid() {
        // ARRANGE
        let harness = Harness::start().await;
        let mut document = document_json("a", 1);
        document.kind = "Other".to_owned();

        // ACT
        let error = harness
            .client
            .apply("tests", &[document])
            .await
            .unwrap_err();

        // ASSERT
        let error = api(&error);
        assert_eq!(error.code, "invalid");
        assert_eq!(error.field.as_deref(), Some("kind"));
        assert_eq!(error.reason.as_deref(), Some("KindMismatch"));
    }

    #[tokio::test]
    async fn update_status_writes_the_status_and_observed_generation() {
        // ARRANGE
        let harness = Harness::start().await;
        harness
            .client
            .apply("tests", &[document_json("a", 1)])
            .await
            .unwrap();
        let update = StatusUpdateJson {
            observed_generation: 1,
            status: json!({ "ready": true }),
        };

        // ACT
        let version = harness
            .client
            .update_status("tests", "a", &update)
            .await
            .unwrap();
        let resource = harness.client.get("tests", "a").await.unwrap();

        // ASSERT
        assert_eq!(version.resource_version, 2);
        assert_eq!(resource.status, json!({ "ready": true }));
        assert_eq!(resource.observed_generation, 1);
    }

    #[tokio::test]
    async fn get_of_a_deleted_resource_is_not_found() {
        // ARRANGE
        let harness = Harness::start().await;
        harness
            .client
            .apply("tests", &[document_json("a", 1)])
            .await
            .unwrap();

        // ACT
        harness.client.delete("tests", "a").await.unwrap();
        let error = harness.client.get("tests", "a").await.unwrap_err();

        // ASSERT
        assert_eq!(code(&error), "not-found");
    }

    #[tokio::test]
    async fn invalid_documents_are_rejected() {
        // ARRANGE
        let harness = Harness::start().await;
        let duplicates = [document_json("a", 1), document_json("a", 2)];
        let zero = [document_json("b", 0)];

        // ACT
        let duplicate = harness
            .client
            .apply("tests", &duplicates)
            .await
            .unwrap_err();
        let zero = harness.client.apply("tests", &zero).await.unwrap_err();

        // ASSERT
        assert_eq!(code(&duplicate), "invalid");
        assert_eq!(code(&zero), "invalid");
    }

    #[tokio::test]
    async fn finalizers_complete_a_two_phase_delete() {
        // ARRANGE
        let harness = Harness::start().await;
        harness
            .client
            .apply("tests", &[document_json("a", 1)])
            .await
            .unwrap();

        // ACT
        let added = harness
            .client
            .add_finalizer("tests", "a", &finalizer())
            .await
            .unwrap();
        let terminating = harness.client.get("tests", "a").await.unwrap();
        harness.client.delete("tests", "a").await.unwrap();
        let marked = harness.client.get("tests", "a").await.unwrap();
        let removed = harness
            .client
            .remove_finalizer("tests", "a", FINALIZER)
            .await
            .unwrap();
        let error = harness.client.get("tests", "a").await.unwrap_err();

        // ASSERT
        assert_eq!(added.resource_version, 2);
        assert_eq!(terminating.finalizers, vec![FINALIZER.to_owned()]);
        assert_eq!(marked.deletion_timestamp, Some(0));
        assert_eq!(removed.resource_version, 4);
        assert_eq!(code(&error), "not-found");
    }

    #[tokio::test]
    async fn adding_a_finalizer_to_a_terminating_resource_conflicts() {
        // ARRANGE
        let harness = Harness::start().await;
        harness
            .client
            .apply("tests", &[document_json("a", 1)])
            .await
            .unwrap();
        harness
            .client
            .add_finalizer("tests", "a", &finalizer())
            .await
            .unwrap();
        harness.client.delete("tests", "a").await.unwrap();

        // ACT
        let error = harness
            .client
            .add_finalizer("tests", "a", &finalizer())
            .await
            .unwrap_err();

        // ASSERT
        assert_eq!(code(&error), "conflict");
    }

    #[tokio::test]
    async fn watch_streams_an_added_event_then_a_bookmark() {
        // ARRANGE
        let harness = Harness::start().await;
        harness
            .client
            .apply("tests", &[document_json("a", 1)])
            .await
            .unwrap();

        // ACT
        let mut events = harness.client.watch("tests", 0).await.unwrap();
        let added = timeout(WAIT, events.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let bookmark = timeout(WAIT, events.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();

        // ASSERT
        assert!(matches!(added, WatchEventJson::Added { .. }));
        assert!(matches!(bookmark, WatchEventJson::Bookmark { version: 1 }));
    }

    #[tokio::test]
    async fn journal_records_are_returned_by_key() {
        // ARRANGE
        let harness = Harness::start().await;
        let entry = journal_entry("a");

        // ACT
        harness.client.record_journal(&entry).await.unwrap();
        let recorded = harness.client.journal("tests", "a").await.unwrap();
        let missing = harness.client.journal("tests", "b").await.unwrap();

        // ASSERT
        assert_eq!(recorded, vec![entry]);
        assert_eq!(missing, []);
    }

    #[tokio::test]
    async fn journal_records_are_returned_in_insertion_order() {
        // ARRANGE
        let harness = Harness::start().await;
        let mut first = journal_entry("a");
        first.reconcile_id = 1;
        let mut second = journal_entry("a");
        second.reconcile_id = 2;

        // ACT
        harness.client.record_journal(&first).await.unwrap();
        harness.client.record_journal(&second).await.unwrap();
        let recorded = harness.client.journal("tests", "a").await.unwrap();

        // ASSERT
        let ids: Vec<u64> = recorded.iter().map(|entry| entry.reconcile_id).collect();
        assert_eq!(ids, vec![1, 2]);
    }

    #[tokio::test]
    async fn journal_per_key_capacity_keeps_the_newest_entries() {
        // ARRANGE
        const CAPACITY: u64 = 256;
        let harness = Harness::start().await;

        // ACT
        record_journal_ids(&harness.client, CAPACITY).await;
        let recorded = harness.client.journal("tests", "a").await.unwrap();

        // ASSERT
        assert_eq!(recorded.len(), usize::try_from(CAPACITY).unwrap());
        assert_eq!(recorded.first().unwrap().reconcile_id, 1);
        assert_eq!(recorded.last().unwrap().reconcile_id, CAPACITY);
    }

    #[tokio::test]
    async fn journal_unknown_plural_is_not_found() {
        // ARRANGE
        let harness = Harness::start().await;

        // ACT
        let (status, _body) =
            raw(harness.socket(), Method::GET, "/v1/journal/widgets/a", b"").await;

        // ASSERT
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn journal_missing_name_is_not_found() {
        // ARRANGE
        let harness = Harness::start().await;

        // ACT
        let (status, _body) = raw(harness.socket(), Method::GET, "/v1/journal", b"").await;

        // ASSERT
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn journal_extra_segment_is_not_found() {
        // ARRANGE
        let harness = Harness::start().await;

        // ACT
        let (status, _body) = raw(
            harness.socket(),
            Method::GET,
            "/v1/journal/tests/a/extra",
            b"",
        )
        .await;

        // ASSERT
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn journal_invalid_json_is_a_bad_request() {
        // ARRANGE
        let harness = Harness::start().await;

        // ACT
        let (status, _body) = raw(harness.socket(), Method::POST, "/v1/journal", b"not json").await;

        // ASSERT
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn journal_unknown_kind_is_not_found() {
        // ARRANGE
        let harness = Harness::start().await;
        let mut entry = journal_entry("a");
        entry.key.kind = "Widget".to_owned();
        let body = serde_json::to_vec(&entry).unwrap();

        // ACT
        let (status, _body) = raw(harness.socket(), Method::POST, "/v1/journal", &body).await;

        // ASSERT
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn journal_non_default_namespace_is_not_found() {
        // ARRANGE
        let harness = Harness::start().await;
        let mut entry = journal_entry("a");
        entry.key.namespace = "other".to_owned();
        let body = serde_json::to_vec(&entry).unwrap();

        // ACT
        let (status, _body) = raw(harness.socket(), Method::POST, "/v1/journal", &body).await;

        // ASSERT
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn invalid_json_is_a_bad_request() {
        // ARRANGE
        let harness = Harness::start().await;

        // ACT
        let (status, body) = raw(harness.socket(), Method::POST, "/v1/tests", b"not json").await;

        // ASSERT
        let error = serde_json::from_slice::<ApiErrorJson>(&body).unwrap();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(error.code, "invalid");
        assert_eq!(error.reason.as_deref(), Some("InvalidJson"));
    }

    #[tokio::test]
    async fn unknown_plural_is_not_found() {
        // ARRANGE
        let harness = Harness::start().await;

        // ACT
        let error = harness.client.list("widgets").await.unwrap_err();

        // ASSERT
        assert_eq!(code(&error), "not-found");
    }
}
