//! TLS HTTP/2 integration tests for VM routes through apid.

extern crate alloc;

mod common;
mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::route::Method;
    use api::vm::{
        Config, CreateRequest, CreateResponse, Disk, DiskUsage, Hypervisor, Info, List, SerialLog,
        State, StopRequest, UploadResponse,
    };
    use api_http::body::{Body, Lines};
    use api_http::client::Client;
    use apid::proxy::BackendPool;
    use config::auth::{State as AuthState, User};
    use config::permission::Permission;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use tls_client::client::Connector;
    use tls_client::tofu::State as TofuState;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;
    use tokio::task::JoinHandle;

    use crate::common::{self, Material};
    use crate::fixtures::mock_backend::MockBackend;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];
    const TIMEOUT: Duration = Duration::from_secs(2);
    const VM_ROUTES: [RouteSpec; 8] = [
        (Method::Post, "/v1/vms", Permission::VmCreate),
        (Method::Post, "/v1/vms/vm-1/start", Permission::VmStart),
        (Method::Post, "/v1/vms/vm-1/stop", Permission::VmStop),
        (Method::Delete, "/v1/vms/vm-1", Permission::VmDelete),
        (Method::Get, "/v1/vms/vm-1", Permission::VmRead),
        (Method::Get, "/v1/vms", Permission::VmRead),
        (
            Method::Put,
            "/v1/vms/vm-1/files?filename=kernel",
            Permission::VmUpload,
        ),
        (Method::Get, "/v1/vms/vm-1/serial-log", Permission::VmRead),
    ];
    type RouteSpec = (Method, &'static str, Permission);

    async fn serve_tls(
        listener: TcpListener,
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        auth: Option<AuthState>,
    ) {
        apid::run_with_pool(
            &listener,
            &acceptor,
            core::future::pending::<()>(),
            false,
            pool,
            auth,
        )
        .await;
    }

    async fn start_server(
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        auth: Option<AuthState>,
    ) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(serve_tls(listener, acceptor, pool, auth));

        (addr, handle)
    }

    async fn connect_client(connector: Connector) -> Client {
        let stream = connector.connect().await.expect("TLS connect");

        api_http::client::handshake(stream, TIMEOUT)
            .await
            .expect("HTTP/2 handshake")
    }

    async fn http_client(addr: &str) -> Client {
        let connector =
            Connector::tofu(addr, TofuState::default(), None, ALPN).expect("TOFU connector");

        connect_client(connector).await
    }

    async fn mtls_client(addr: &str, material: &Material) -> Client {
        let connector = Connector::mtls(
            addr,
            "muak-server",
            material.ca_pem.as_bytes(),
            material.client_cert_pem.as_bytes(),
            material.client_key_pem.as_bytes(),
            ALPN,
        )
        .expect("mTLS connector");

        connect_client(connector).await
    }

    fn auth_state(material: &Material, permissions: Vec<Permission>) -> AuthState {
        AuthState {
            users: vec![User {
                fingerprint: material.client_fingerprint.clone(),
                permissions,
            }],
            revoked: Vec::new(),
        }
    }

    fn admin_auth(material: &Material) -> AuthState {
        auth_state(material, vec![Permission::Admin])
    }

    fn sample_config() -> Config {
        Config {
            name: "vm-one".to_owned(),
            cpus: 2,
            memory_mb: 512,
            kernel: "kernel".to_owned(),
            initrd: String::new(),
            cmdline: "console=ttyS0".to_owned(),
            disks: vec![Disk {
                path: "disk0".to_owned(),
                readonly: false,
            }],
            hypervisor: Hypervisor::Firecracker,
            root_disk_size_mb: 1024,
        }
    }

    fn sample_info() -> Info {
        Info {
            vm_id: "vm-1".to_owned(),
            name: "vm-one".to_owned(),
            state: State::Running,
            config: sample_config(),
            pid: 42,
            created_at: 10,
            started_at: 11,
            tap_device: "tap-1".to_owned(),
            mac_address: "02:00:00:00:00:01".to_owned(),
            disk_usage: Some(DiskUsage {
                used_bytes: 10,
                quota_bytes: 100,
                usage_percent: 10.0,
            }),
        }
    }

    fn create_response(create: &CreateRequest) -> Result<Response<Body>, ApiError> {
        if create.config.name != "vm-one" {
            return Err(ApiError::invalid_request("unexpected config"));
        }

        api_http::json::response(
            StatusCode::CREATED,
            &CreateResponse {
                vm_id: "vm-1".to_owned(),
            },
        )
    }

    async fn upload_response(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let content_type = request
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let bytes = api_http::upload::read_body(request.into_body(), 1024).await?;
        let response = UploadResponse {
            path: format!("{content_type}|{}", String::from_utf8_lossy(&bytes)),
        };

        api_http::json::response(StatusCode::CREATED, &response)
    }

    async fn typed_backend(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let method = request.method().as_str().to_owned();
        let path = request.uri().path().to_owned();
        let query = request.uri().query().map(str::to_owned);

        match (method.as_str(), path.as_str()) {
            ("POST", "/v1/vms") => {
                let create: CreateRequest = api_http::json::read(request).await?;

                create_response(&create)
            }
            ("GET", "/v1/vms/vm-1") => api_http::json::response(StatusCode::OK, &sample_info()),
            ("GET", "/v1/vms") => api_http::json::response(
                StatusCode::OK,
                &List {
                    vms: vec![sample_info()],
                },
            ),
            ("GET", "/v1/vms/vm-1/serial-log") if query.as_deref() == Some("tail_lines=2") => {
                api_http::json::response(
                    StatusCode::OK,
                    &SerialLog {
                        output: "booting".to_owned(),
                    },
                )
            }
            ("PUT", "/v1/vms/vm-1/files") if query.as_deref() == Some("filename=kernel") => {
                upload_response(request).await
            }
            _ => Err(ApiError::invalid_request("unexpected request")),
        }
    }

    async fn no_content_backend(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let method = request.method().as_str();
        let path = request.uri().path();

        match (method, path) {
            ("POST", "/v1/vms/vm-1/start" | "/v1/vms/vm-1/stop" | "/v1/vms")
            | ("DELETE", "/v1/vms/vm-1")
            | ("GET", "/v1/vms/vm-1" | "/v1/vms" | "/v1/vms/vm-1/serial-log")
            | ("PUT", "/v1/vms/vm-1/files") => Ok(api_http::json::no_content()),
            _ => Err(ApiError::invalid_request("unexpected request")),
        }
    }

    async fn read_error(response: Response<Incoming>) -> ApiError {
        api_http::json::expect::<List>(response)
            .await
            .expect_err("expected JSON error response")
    }

    fn path_request(method: Method, path: &str) -> Request<Body> {
        api_http::client::empty_request(method, path).expect("request")
    }

    async fn send_chunks(tx: mpsc::Sender<Bytes>) {
        let _first = tx.send(Bytes::from_static(b"chunk-one")).await;
        let _second = tx.send(Bytes::from_static(b"chunk-two")).await;
    }

    async fn assert_route_error(client: &mut Client, route: &RouteSpec, expected: Code) {
        let response = tokio::time::timeout(TIMEOUT, client.send(path_request(route.0, route.1)))
            .await
            .expect("send timed out")
            .expect("send request");
        let status = response.status();
        let error = read_error(response).await;
        assert_eq!(status.as_u16(), expected.http_status(), "{route:?}");
        assert_eq!(error.code(), expected, "{route:?}");
    }

    async fn assert_route_allowed(
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        material: &Material,
        index: usize,
    ) {
        let route = &VM_ROUTES[index];
        let auth = auth_state(material, vec![route.2]);
        let (addr, server) = start_server(acceptor, pool, Some(auth)).await;
        let mut client = mtls_client(&addr, material).await;
        let response = tokio::time::timeout(TIMEOUT, client.send(path_request(route.0, route.1)))
            .await
            .expect("send timed out")
            .expect("send request");
        assert_eq!(response.status(), StatusCode::NO_CONTENT, "{route:?}");
        server.abort();
    }

    #[tokio::test]
    async fn vm_json_routes_proxy_typed_responses() {
        // ARRANGE
        let backend = MockBackend::start(typed_backend).expect("mock backend");
        let pool = Arc::new(BackendPool::with_workloadd_socket(
            backend.socket_path().to_str().expect("socket path"),
        ));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, pool, Some(admin_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let create_request = api_http::client::json_request(
            Method::Post,
            "/v1/vms",
            &CreateRequest {
                config: sample_config(),
            },
        )
        .expect("create request");
        let get_request = path_request(Method::Get, "/v1/vms/vm-1");
        let list_request = path_request(Method::Get, "/v1/vms");
        let serial_request = path_request(Method::Get, "/v1/vms/vm-1/serial-log?tail_lines=2");

        // ACT
        let created: CreateResponse = client.call(create_request, TIMEOUT).await.expect("create");
        let info: Info = client.call(get_request, TIMEOUT).await.expect("get");
        let list: List = client.call(list_request, TIMEOUT).await.expect("list");
        let serial: SerialLog = client.call(serial_request, TIMEOUT).await.expect("serial");

        // ASSERT
        assert_eq!(created.vm_id, "vm-1");
        assert_eq!(info, sample_info());
        assert_eq!(list.vms, vec![sample_info()]);
        assert_eq!(serial.output, "booting");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn vm_no_content_routes_proxy_204() {
        // ARRANGE
        let backend = MockBackend::start(no_content_backend).expect("mock backend");
        let pool = Arc::new(BackendPool::with_workloadd_socket(
            backend.socket_path().to_str().expect("socket path"),
        ));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, pool, Some(admin_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let start_request = path_request(Method::Post, "/v1/vms/vm-1/start");
        let stop_request = api_http::client::json_request(
            Method::Post,
            "/v1/vms/vm-1/stop",
            &StopRequest { force: true },
        )
        .expect("stop request");
        let delete_request = path_request(Method::Delete, "/v1/vms/vm-1");

        // ACT
        let start = client.call_empty(start_request, TIMEOUT).await;
        let stop = client.call_empty(stop_request, TIMEOUT).await;
        let delete = client.call_empty(delete_request, TIMEOUT).await;

        // ASSERT
        start.expect("start 204");
        stop.expect("stop 204");
        delete.expect("delete 204");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn vm_upload_streams_raw_body_and_query_through_rbac() {
        // ARRANGE
        let backend = MockBackend::start(typed_backend).expect("mock backend");
        let pool = Arc::new(BackendPool::with_workloadd_socket(
            backend.socket_path().to_str().expect("socket path"),
        ));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, pool, Some(admin_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let (tx, rx) = mpsc::channel(2);
        tokio::spawn(send_chunks(tx));
        let request = api_http::client::raw_request(
            Method::Put,
            "/v1/vms/vm-1/files?filename=kernel",
            "application/octet-stream",
            Body::Lines(Lines::new(rx)),
        )
        .expect("upload request");

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("upload request");
        let status = response.status();
        let uploaded: UploadResponse = api_http::json::expect(response).await.expect("upload");

        // ASSERT
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(uploaded.path, "application/octet-stream|chunk-onechunk-two");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn vm_routes_deny_unauthenticated_and_missing_permissions() {
        // ARRANGE
        let backend = MockBackend::start(no_content_backend).expect("mock backend");
        let pool = Arc::new(BackendPool::with_workloadd_socket(
            backend.socket_path().to_str().expect("socket path"),
        ));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let denied_auth = auth_state(&material, vec![Permission::SecurityRead]);
        let (denied_addr, denied_server) =
            start_server(acceptor.clone(), Arc::clone(&pool), Some(denied_auth)).await;
        let mut denied_client = mtls_client(&denied_addr, &material).await;
        let (anonymous_addr, anonymous_server) =
            start_server(acceptor, pool, Some(admin_auth(&material))).await;
        let mut anonymous_client = http_client(&anonymous_addr).await;

        // ACT & ASSERT
        assert_route_error(&mut denied_client, &VM_ROUTES[0], Code::PermissionDenied).await;
        assert_route_error(&mut denied_client, &VM_ROUTES[1], Code::PermissionDenied).await;
        assert_route_error(&mut denied_client, &VM_ROUTES[2], Code::PermissionDenied).await;
        assert_route_error(&mut denied_client, &VM_ROUTES[3], Code::PermissionDenied).await;
        assert_route_error(&mut denied_client, &VM_ROUTES[4], Code::PermissionDenied).await;
        assert_route_error(&mut denied_client, &VM_ROUTES[5], Code::PermissionDenied).await;
        assert_route_error(&mut denied_client, &VM_ROUTES[6], Code::PermissionDenied).await;
        assert_route_error(&mut denied_client, &VM_ROUTES[7], Code::PermissionDenied).await;

        assert_route_error(&mut anonymous_client, &VM_ROUTES[0], Code::Unauthenticated).await;
        assert_route_error(&mut anonymous_client, &VM_ROUTES[1], Code::Unauthenticated).await;
        assert_route_error(&mut anonymous_client, &VM_ROUTES[2], Code::Unauthenticated).await;
        assert_route_error(&mut anonymous_client, &VM_ROUTES[3], Code::Unauthenticated).await;
        assert_route_error(&mut anonymous_client, &VM_ROUTES[4], Code::Unauthenticated).await;
        assert_route_error(&mut anonymous_client, &VM_ROUTES[5], Code::Unauthenticated).await;
        assert_route_error(&mut anonymous_client, &VM_ROUTES[6], Code::Unauthenticated).await;
        assert_route_error(&mut anonymous_client, &VM_ROUTES[7], Code::Unauthenticated).await;

        denied_server.abort();
        anonymous_server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn vm_routes_allow_matching_permissions() {
        // ARRANGE
        let backend = MockBackend::start(no_content_backend).expect("mock backend");
        let pool = Arc::new(BackendPool::with_workloadd_socket(
            backend.socket_path().to_str().expect("socket path"),
        ));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);

        // ACT & ASSERT
        assert_route_allowed(acceptor.clone(), Arc::clone(&pool), &material, 0).await;
        assert_route_allowed(acceptor.clone(), Arc::clone(&pool), &material, 1).await;
        assert_route_allowed(acceptor.clone(), Arc::clone(&pool), &material, 2).await;
        assert_route_allowed(acceptor.clone(), Arc::clone(&pool), &material, 3).await;
        assert_route_allowed(acceptor.clone(), Arc::clone(&pool), &material, 4).await;
        assert_route_allowed(acceptor.clone(), Arc::clone(&pool), &material, 5).await;
        assert_route_allowed(acceptor.clone(), Arc::clone(&pool), &material, 6).await;
        assert_route_allowed(acceptor, pool, &material, 7).await;
        backend.shutdown().await;
    }
}
