//! Integration tests for the typed endpoint client facade.

mod common;

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use api::auth::CsrState;
    use api::error::{ApiError, Code};
    use api::log::Entries;
    use api::provision::install::{Event, Request as InstallRequest};
    use api::provision::update::{PrepareEvent, PrepareRequest};
    use api::vm::UploadResponse;
    use api_http::body::Body;
    use api_http::client::{auth, logs, power, provision, vm};
    use hyper::body::{Bytes, Incoming};
    use hyper::header::CONTENT_TYPE;
    use hyper::{Request, Response, StatusCode};
    use tokio::sync::mpsc;

    use crate::common::{self, TestServer};

    const TIMEOUT: Duration = Duration::from_secs(2);

    async fn power_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "POST"
            || !matches!(
                request.uri().path(),
                "/v1/power/reboot" | "/v1/power/shutdown"
            )
        {
            return Err(ApiError::invalid_request("unexpected power request"));
        }

        Ok(api_http::json::no_content())
    }

    async fn list_logs_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET"
            || request.uri().path() != "/v1/logs"
            || request.uri().query() != Some("service=api%20gateway&tail=5")
        {
            return Err(ApiError::invalid_request("unexpected logs request"));
        }

        api_http::json::response(
            StatusCode::OK,
            &Entries {
                entries: Vec::new(),
            },
        )
    }

    async fn list_logs_without_filters_handler(
        request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET"
            || request.uri().path() != "/v1/logs"
            || request.uri().query().is_some()
        {
            return Err(ApiError::invalid_request("unexpected logs request"));
        }

        api_http::json::response(
            StatusCode::OK,
            &Entries {
                entries: Vec::new(),
            },
        )
    }

    async fn csr_status_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET" || request.uri().path() != "/v1/auth/csrs/a%20b%2Fc" {
            return Err(ApiError::invalid_request("unexpected csr status request"));
        }

        api_http::json::response(StatusCode::OK, &CsrState::Pending)
    }

    async fn upload_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "PUT"
            || request.uri().path() != "/v1/vms/vm-1/files"
            || request.uri().query() != Some("filename=my%20file%2Ebin")
        {
            return Err(ApiError::invalid_request("unexpected upload request"));
        }
        let content_type = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if content_type != "application/octet-stream" {
            return Err(ApiError::unsupported_media_type("unexpected content type"));
        }
        let body = api_http::upload::read_body(request.into_body(), 1024).await?;
        if body != b"payload" {
            return Err(ApiError::invalid_request("unexpected upload body"));
        }

        api_http::json::response(
            StatusCode::CREATED,
            &UploadResponse {
                path: "vm-1/kernel".to_owned(),
            },
        )
    }

    async fn follow_logs_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET"
            || request.uri().path() != "/v1/logs/follow"
            || request.uri().query() != Some("service=kernel")
        {
            return Err(ApiError::invalid_request("unexpected follow request"));
        }
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let _sent = tx
                .send(Bytes::from_static(
                    b"{\"timestamp\":1,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"live\",\"level\":\"info\"}\n",
                ))
                .await;
        });

        Ok(api_http::ndjson::response(rx))
    }

    async fn follow_logs_without_filter_handler(
        request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET"
            || request.uri().path() != "/v1/logs/follow"
            || request.uri().query().is_some()
        {
            return Err(ApiError::invalid_request("unexpected follow request"));
        }
        let (tx, rx) = mpsc::channel(1);
        drop(tx);

        Ok(api_http::ndjson::response(rx))
    }

    async fn prepare_update_handler(
        request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "POST" || request.uri().path() != "/v1/updates/prepare" {
            return Err(ApiError::invalid_request("unexpected prepare request"));
        }
        let body: PrepareRequest = api_http::json::read(request).await?;
        if body.version != "v2.0.0" {
            return Err(ApiError::invalid_request("unexpected prepare body"));
        }
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let _sent = tx
                .send(Bytes::from_static(
                    b"{\"type\":\"prepared\",\"update_id\":\"update-1\"}\n",
                ))
                .await;
        });

        Ok(api_http::ndjson::response(rx))
    }

    async fn install_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "POST" || request.uri().path() != "/v1/install" {
            return Err(ApiError::invalid_request("unexpected install request"));
        }
        let body: InstallRequest = api_http::json::read(request).await?;
        if body.config != "cfg" {
            return Err(ApiError::invalid_request("unexpected install body"));
        }
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let _sent = tx
                .send(Bytes::from_static(
                    b"{\"type\":\"message\",\"message\":\"installing\"}\n",
                ))
                .await;
        });

        Ok(api_http::ndjson::response(rx))
    }

    #[tokio::test]
    async fn power_calls_send_post_and_accept_no_content() {
        // ARRANGE
        let server = TestServer::start(power_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let reboot = power::reboot(&mut client, TIMEOUT).await;
        let shutdown = power::shutdown(&mut client, TIMEOUT).await;

        // ASSERT
        reboot.expect("reboot");
        shutdown.expect("shutdown");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn list_logs_encodes_query_values_and_omits_absent_filters() {
        // ARRANGE
        let server = TestServer::start(list_logs_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let entries = logs::list(&mut client, Some("api gateway"), 5, TIMEOUT)
            .await
            .expect("list logs");

        // ASSERT
        assert_eq!(entries.entries, Vec::new());
        drop(client);
        server.stop().await.expect("server stops");
    }

    #[tokio::test]
    async fn list_logs_omits_zero_tail_and_absent_service() {
        // ARRANGE
        let server = TestServer::start(list_logs_without_filters_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let entries = logs::list(&mut client, None, 0, TIMEOUT)
            .await
            .expect("list logs");

        // ASSERT
        assert_eq!(entries.entries, Vec::new());
        drop(client);
        server.stop().await.expect("server stops");
    }

    #[tokio::test]
    async fn follow_logs_without_service_has_no_query() {
        // ARRANGE
        let server = TestServer::start(follow_logs_without_filter_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let response = logs::follow(&mut client, None).await.expect("follow logs");
        let status = response.status();
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");
        let entry = lines.next::<api::log::Entry>().await.expect("decode end");

        // ASSERT
        assert_eq!(status, StatusCode::OK);
        assert!(entry.is_none());
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn csr_status_encodes_path_parameters() {
        // ARRANGE
        let server = TestServer::start(csr_status_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let status = auth::csr_status(&mut client, "a b/c", TIMEOUT)
            .await
            .expect("csr status");

        // ASSERT
        assert_eq!(status, CsrState::Pending);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn upload_vm_file_sends_raw_body_and_typed_query() {
        // ARRANGE
        let server = TestServer::start(upload_handler).await;
        let mut client = common::connect(server.path()).await;
        let body = Body::Full(Bytes::from_static(b"payload"));

        // ACT
        let uploaded = vm::upload_file(&mut client, "vm-1", "my file.bin", body, TIMEOUT)
            .await
            .expect("upload");

        // ASSERT
        assert_eq!(uploaded.path, "vm-1/kernel");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn follow_logs_streams_typed_ndjson_entries() {
        // ARRANGE
        let server = TestServer::start(follow_logs_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let response = logs::follow(&mut client, Some("kernel"))
            .await
            .expect("follow logs");
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");
        let entry = lines
            .next::<api::log::Entry>()
            .await
            .expect("decode entry")
            .expect("entry");

        // ASSERT
        assert_eq!(entry.service, "kernel");
        assert_eq!(entry.message, "live");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn prepare_update_sends_json_and_streams_ndjson_events() {
        // ARRANGE
        let server = TestServer::start(prepare_update_handler).await;
        let mut client = common::connect(server.path()).await;
        let body = PrepareRequest {
            version: "v2.0.0".to_owned(),
            config: None,
            force: false,
            offline: false,
        };

        // ACT
        let response = provision::prepare_update(&mut client, &body)
            .await
            .expect("prepare update");
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");
        let event = lines
            .next::<PrepareEvent>()
            .await
            .expect("decode event")
            .expect("event");

        // ASSERT
        assert_eq!(
            event,
            PrepareEvent::Prepared {
                update_id: "update-1".to_owned(),
            }
        );
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn install_sends_json_and_streams_ndjson_events() {
        // ARRANGE
        let server = TestServer::start(install_handler).await;
        let mut client = common::connect(server.path()).await;
        let body = InstallRequest {
            force: false,
            config: "cfg".to_owned(),
            csr: "csr".to_owned(),
            allow_system_disk: false,
        };

        // ACT
        let response = provision::install(&mut client, &body)
            .await
            .expect("install");
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");
        let event = lines
            .next::<Event>()
            .await
            .expect("decode event")
            .expect("event");

        // ASSERT
        assert_eq!(
            event,
            Event::Message {
                message: "installing".to_owned(),
            }
        );
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn typed_client_maps_http_errors() {
        // ARRANGE
        let server = TestServer::start(list_logs_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let error = logs::list(&mut client, None, 0, TIMEOUT)
            .await
            .expect_err("unexpected query must fail");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        drop(client);
        server.abort().await;
    }
}
