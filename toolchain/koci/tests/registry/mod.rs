extern crate alloc;

pub(crate) mod resume;

use alloc::sync::Arc;
use core::mem;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use core::time::Duration;
use std::collections::HashMap;
use std::io::{Error as IoError, ErrorKind, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::thread;

type RouteKey = (String, String);

#[derive(Clone, Debug)]
pub(crate) struct RecordedRequest {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) headers: HashMap<String, String>,
    pub(crate) body: Vec<u8>,
}

/// Tracks how many requests the server handles at the same time.
#[derive(Default)]
struct Gauge {
    active: AtomicUsize,
    peak: AtomicUsize,
}

impl Gauge {
    fn enter(&self) {
        let in_flight = self.active.fetch_add(1, Ordering::SeqCst).saturating_add(1);
        self.raise_peak(in_flight);
    }

    /// Record that one fewer request is in flight.
    fn exit(&self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
    }

    /// Raise the recorded peak when `in_flight` exceeds it.
    fn raise_peak(&self, in_flight: usize) {
        let mut recorded = self.peak.load(Ordering::SeqCst);
        while in_flight > recorded {
            let exchanged =
                self.peak
                    .compare_exchange(recorded, in_flight, Ordering::SeqCst, Ordering::SeqCst);
            match exchanged {
                Ok(_) => break,
                Err(current) => recorded = current,
            }
        }
    }

    fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}

struct Routes {
    fixed: HashMap<RouteKey, HttpResponse>,
    overrides: Mutex<HashMap<RouteKey, HttpResponse>>,
}

struct State {
    pushed: Mutex<HashMap<String, Vec<u8>>>,
    uploads: Mutex<HashMap<String, Vec<u8>>>,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    gauge: Arc<Gauge>,
}

pub(crate) struct MockRegistry {
    address: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    routes: Arc<Routes>,
    shutdown: Arc<AtomicBool>,
    connections: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
    gauge: Arc<Gauge>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockRegistry {
    pub(crate) fn start(mut routes: HashMap<RouteKey, HttpResponse>) -> Result<Self, IoError> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;

        let address = listener.local_addr()?.to_string();
        routes
            .entry(("GET".to_owned(), "/v2/".to_owned()))
            .or_insert_with(HttpResponse::ok);
        let routes = Arc::new(Routes {
            fixed: routes,
            overrides: Mutex::new(HashMap::new()),
        });
        let requests = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(Mutex::new(Vec::new()));
        let gauge = Arc::new(Gauge::default());

        let thread_routes = Arc::clone(&routes);
        let thread_shutdown = Arc::clone(&shutdown);
        let thread_connections = Arc::clone(&connections);
        let thread_state = Arc::new(State {
            pushed: Mutex::new(HashMap::new()),
            uploads: Mutex::new(HashMap::new()),
            requests: Arc::clone(&requests),
            gauge: Arc::clone(&gauge),
        });

        let handle = thread::spawn(move || {
            run_registry_server(
                &listener,
                &thread_routes,
                &thread_state,
                &thread_shutdown,
                &thread_connections,
            );
        });

        Ok(Self {
            address,
            requests,
            routes,
            shutdown,
            connections,
            gauge,
            handle: Some(handle),
        })
    }

    /// Peak number of requests the server processed at the same time.
    #[must_use = "the test asserts on the request concurrency"]
    pub(crate) fn max_concurrent(&self) -> usize {
        self.gauge.peak()
    }

    /// Replace the response served for one method and path from now on.
    pub(crate) fn set_response(&self, method: &str, path: &str, response: HttpResponse) {
        self.routes
            .overrides
            .lock()
            .expect("lock mock registry overrides")
            .insert((method.to_ascii_uppercase(), path.to_owned()), response);
    }

    /// Stop accepting requests while keeping the recorded request log readable.
    pub(crate) fn stop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            drop(handle.join());
        }
    }

    #[must_use = "the test needs the reference to pull the image"]
    pub(crate) fn reference(&self, repository: &str, tag: &str) -> String {
        format!("{}/{repository}:{tag}", self.address)
    }

    #[must_use = "the test needs the reference to pull the image"]
    pub(crate) fn digest_reference(&self, repository: &str, digest: &str) -> String {
        format!("{}/{repository}@{digest}", self.address)
    }

    pub(crate) fn request(
        &self,
        method: &str,
        path: &str,
    ) -> Result<Option<RecordedRequest>, IoError> {
        let method = method.to_ascii_uppercase();
        let requests = self
            .requests
            .lock()
            .map_err(|_error| IoError::other("request log mutex poisoned"))?;

        Ok(requests
            .iter()
            .find(|request| request.method == method && request.path == path)
            .cloned())
    }

    /// Recorded requests matching `method` and `path`, in arrival order.
    pub(crate) fn matching(
        &self,
        method: &str,
        path: &str,
    ) -> Result<Vec<RecordedRequest>, IoError> {
        let method = method.to_ascii_uppercase();
        let requests = self
            .requests
            .lock()
            .map_err(|_error| IoError::other("request log mutex poisoned"))?;

        Ok(requests
            .iter()
            .filter(|request| request.method == method && request.path == path)
            .cloned()
            .collect())
    }

    /// Number of recorded requests matching `method` and `path`.
    pub(crate) fn count(&self, method: &str, path: &str) -> Result<usize, IoError> {
        let method = method.to_ascii_uppercase();
        let requests = self
            .requests
            .lock()
            .map_err(|_error| IoError::other("request log mutex poisoned"))?;

        Ok(requests
            .iter()
            .filter(|request| request.method == method && request.path == path)
            .count())
    }

    pub(crate) fn puts(&self) -> Result<Vec<RecordedRequest>, IoError> {
        let requests = self
            .requests
            .lock()
            .map_err(|_error| IoError::other("request log mutex poisoned"))?;

        Ok(requests
            .iter()
            .filter(|request| request.method == "PUT")
            .cloned()
            .collect())
    }
}

impl Drop for MockRegistry {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            drop(handle.join());
        }
        let connection_handles = mem::take(
            &mut *self
                .connections
                .lock()
                .expect("lock mock registry connection handles"),
        );
        for handle in connection_handles {
            drop(handle.join());
        }
    }
}

#[derive(Clone)]
pub(crate) struct HttpResponse {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    headers: Vec<(&'static str, String)>,
    delay: Duration,
}

impl HttpResponse {
    #[must_use = "the test needs the response to serve"]
    pub(crate) fn json(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type: "application/vnd.oci.image.manifest.v1+json",
            body,
            headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    #[must_use = "the test needs the response to serve"]
    pub(crate) fn index(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type: "application/vnd.oci.image.index.v1+json",
            body,
            headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    #[must_use = "the test needs the response to serve"]
    pub(crate) fn octet_stream(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type: "application/octet-stream",
            body,
            headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    #[must_use = "the test needs the response to serve"]
    pub(crate) fn ok() -> Self {
        Self {
            status: 200,
            content_type: "text/plain",
            body: Vec::new(),
            headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    /// `202 Accepted` upload-session response pointing at `location`.
    #[must_use = "the test needs the response to serve"]
    pub(crate) fn accepted(location: &'static str) -> Self {
        Self {
            status: 202,
            content_type: "text/plain",
            body: Vec::new(),
            headers: vec![("Location", location.to_owned())],
            delay: Duration::ZERO,
        }
    }

    #[must_use = "the test needs the response to serve"]
    pub(crate) fn bad_request() -> Self {
        Self {
            status: 400,
            content_type: "application/json",
            body: Vec::new(),
            headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    #[must_use = "the test needs the response to serve"]
    pub(crate) fn server_error() -> Self {
        Self {
            status: 500,
            content_type: "text/plain",
            body: b"server error".to_vec(),
            headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    #[must_use = "dropping it discards the injected delay"]
    pub(crate) fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;

        self
    }

    #[must_use = "the test needs the response header to be served"]
    pub(crate) fn with_header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));

        self
    }
}

pub(crate) fn get<T: Into<String>>(path: T, response: HttpResponse) -> (RouteKey, HttpResponse) {
    (("GET".to_owned(), path.into()), response)
}

pub(crate) fn put<T: Into<String>>(path: T, response: HttpResponse) -> (RouteKey, HttpResponse) {
    (("PUT".to_owned(), path.into()), response)
}

pub(crate) fn head<T: Into<String>>(path: T, response: HttpResponse) -> (RouteKey, HttpResponse) {
    (("HEAD".to_owned(), path.into()), response)
}

pub(crate) fn post<T: Into<String>>(path: T, response: HttpResponse) -> (RouteKey, HttpResponse) {
    (("POST".to_owned(), path.into()), response)
}

pub(crate) fn patch<T: Into<String>>(path: T, response: HttpResponse) -> (RouteKey, HttpResponse) {
    (("PATCH".to_owned(), path.into()), response)
}

fn run_registry_server(
    listener: &TcpListener,
    routes: &Arc<Routes>,
    state: &Arc<State>,
    shutdown: &AtomicBool,
    connections: &Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
) {
    loop {
        if shutdown.load(Ordering::SeqCst) {
            break;
        }

        let stream = match accept_connection(listener) {
            Ok(Some(stream)) => stream,
            Ok(None) => continue,
            Err(_) => break,
        };

        let routes = Arc::clone(routes);
        let state = Arc::clone(state);
        let connection_handle = thread::spawn(move || {
            drop(handle_connection(stream, &routes, &state));
        });
        connections
            .lock()
            .expect("lock mock registry connection handles")
            .push(connection_handle);
    }
}

fn accept_connection(listener: &TcpListener) -> Result<Option<TcpStream>, IoError> {
    match listener.accept() {
        Ok((stream, _)) => Ok(Some(stream)),
        Err(error) if error.kind() == ErrorKind::WouldBlock => {
            thread::sleep(Duration::from_millis(10));
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn handle_connection(mut stream: TcpStream, routes: &Routes, state: &State) -> Result<(), IoError> {
    let request = read_request(&mut stream)?;

    let route_key = (request.method.clone(), request.path.clone());
    let route = routes
        .overrides
        .lock()
        .map_err(|_error| IoError::other("override mutex poisoned"))?
        .get(&route_key)
        .cloned()
        .or_else(|| routes.fixed.get(&route_key).cloned());
    let mut response = match route {
        Some(response) => response,
        None => {
            head_manifest_response(routes, &request).unwrap_or_else(|| default_response(&request))
        }
    };

    if request.method == "PUT"
        && response.status == 200
        && let Some(expected) = path_manifest_digest(&request.path)
        && expected != format!("sha256:{}", hex(&request.body))
    {
        response = HttpResponse::bad_request();
    }

    if request.method == "PUT" && response.status == 200 {
        state
            .pushed
            .lock()
            .map_err(|_error| IoError::other("pushed manifest mutex poisoned"))?
            .insert(request.path.clone(), request.body.clone());
    }
    if request.method == "GET"
        && let Some(body) = state
            .pushed
            .lock()
            .map_err(|_error| IoError::other("pushed manifest mutex poisoned"))?
            .get(&request.path)
    {
        response = HttpResponse::json(body.clone());
    }

    confirm_chunk(state, &request, &mut response)?;
    state
        .requests
        .lock()
        .map_err(|_error| IoError::other("request log mutex poisoned"))?
        .push(request);

    write_response(&mut stream, &response, &state.gauge)
}

fn confirm_chunk(
    state: &State,
    request: &RecordedRequest,
    response: &mut HttpResponse,
) -> Result<(), IoError> {
    if request.method != "PATCH" {
        return Ok(());
    }

    let mut sessions = state
        .uploads
        .lock()
        .map_err(|_error| IoError::other("upload session mutex poisoned"))?;
    let session = sessions.entry(request.path.clone()).or_default();
    if request
        .headers
        .get("content-range")
        .is_some_and(|range| range.starts_with("0-"))
    {
        session.clear();
    }
    session.extend_from_slice(&request.body);
    let last = session.len().saturating_sub(1);
    response.headers.push(("Range", format!("0-{last}")));
    if !response.headers.iter().any(|header| header.0 == "Location") {
        response.headers.push(("Location", request.path.clone()));
    }

    Ok(())
}

fn read_request(stream: &mut TcpStream) -> Result<RecordedRequest, IoError> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];

    let header_end = loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Err(IoError::new(
                ErrorKind::UnexpectedEof,
                "connection closed before headers completed",
            ));
        }
        let bytes = chunk
            .get(..read)
            .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "invalid request read size"))?;
        buffer.extend_from_slice(bytes);

        if let Some(header_end) = find_header_end(&buffer) {
            break header_end;
        }

        if buffer.len() > 16 * 1024 {
            return Err(IoError::new(
                ErrorKind::InvalidData,
                "request headers exceed 16 KiB",
            ));
        }
    };

    let header_bytes = buffer
        .get(..header_end)
        .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "invalid request header size"))?;
    let header_text = core::str::from_utf8(header_bytes)
        .map_err(|error| IoError::new(ErrorKind::InvalidData, error))?;

    let mut lines = header_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "missing request line"))?;
    let mut request_parts = request_line.split_whitespace();
    let method = request_parts
        .next()
        .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "missing request method"))?
        .to_owned();
    let path = request_parts
        .next()
        .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "missing request path"))?
        .to_owned();

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }

        let (name, value) = line.split_once(':').ok_or_else(|| {
            IoError::new(
                ErrorKind::InvalidData,
                format!("malformed request header: {line}"),
            )
        })?;
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
    }

    let content_length = headers
        .get("content-length")
        .map(|value| value.parse::<usize>())
        .transpose()
        .map_err(|error| IoError::new(ErrorKind::InvalidData, error))?
        .unwrap_or(0);

    let body_start = header_end
        .checked_add(4)
        .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "invalid request header size"))?;
    let mut body = buffer
        .get(body_start..)
        .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "invalid request body offset"))?
        .to_vec();
    while body.len() < content_length {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Err(IoError::new(
                ErrorKind::UnexpectedEof,
                "connection closed before request body completed",
            ));
        }
        let bytes = chunk
            .get(..read)
            .ok_or_else(|| IoError::new(ErrorKind::InvalidData, "invalid request read size"))?;
        body.extend_from_slice(bytes);
    }
    body.truncate(content_length);

    Ok(RecordedRequest {
        method,
        path,
        headers,
        body,
    })
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn write_response(
    stream: &mut TcpStream,
    response: &HttpResponse,
    gauge: &Gauge,
) -> Result<(), IoError> {
    gauge.enter();
    let written = write_stream(stream, response);
    gauge.exit();

    written
}

fn write_stream(stream: &mut TcpStream, response: &HttpResponse) -> Result<(), IoError> {
    if !response.delay.is_zero() {
        thread::sleep(response.delay);
    }

    let reason = match response.status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        404 => "Not Found",
        _ => "Error",
    };

    let mut headers = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nContent-Type: {}\r\n",
        response.status,
        reason,
        response.body.len(),
        response.content_type,
    );
    for &(name, ref value) in &response.headers {
        headers.push_str(name);
        headers.push_str(": ");
        headers.push_str(value);
        headers.push_str("\r\n");
    }
    headers.push_str("Connection: close\r\n\r\n");

    stream.write_all(headers.as_bytes())?;
    stream.write_all(&response.body)?;
    stream.flush()
}

fn not_found_response() -> HttpResponse {
    HttpResponse {
        status: 404,
        content_type: "text/plain",
        body: b"not found".to_vec(),
        headers: Vec::new(),
        delay: Duration::ZERO,
    }
}

// Synthesize a manifest HEAD from its GET route, digest header included.
fn head_manifest_response(routes: &Routes, request: &RecordedRequest) -> Option<HttpResponse> {
    if request.method != "HEAD" || !request.path.contains("/manifests/") {
        return None;
    }
    let key = ("GET".to_owned(), request.path.clone());
    let response = routes
        .overrides
        .lock()
        .ok()?
        .get(&key)
        .cloned()
        .or_else(|| routes.fixed.get(&key).cloned())?;

    Some(head_from(response))
}

fn head_from(response: HttpResponse) -> HttpResponse {
    if response.status != 200 {
        return HttpResponse {
            body: Vec::new(),
            ..response
        };
    }
    let digest = format!("sha256:{}", hex(&response.body));

    HttpResponse {
        body: Vec::new(),
        headers: vec![("Docker-Content-Digest", digest)],
        ..response
    }
}

/// Response for unrouted request.
fn default_response(request: &RecordedRequest) -> HttpResponse {
    if let Some(response) = fixture_config_response(request) {
        return response;
    }

    if request.method == "PUT" {
        HttpResponse::ok()
    } else {
        not_found_response()
    }
}

/// Serves the standard fixture image config blob for single-arch manifests.
fn fixture_config_response(request: &RecordedRequest) -> Option<HttpResponse> {
    if request.method != "GET" && request.method != "HEAD" {
        return None;
    }

    ["amd64", "arm64", "riscv64"].iter().find_map(|arch| {
        let digest = crate::fixtures::config_digest_for(arch);
        request
            .path
            .ends_with(&format!("/blobs/{digest}"))
            .then(|| HttpResponse::octet_stream(crate::fixtures::config_blob_for(arch)))
    })
}

/// Digest embedded in a manifest path, when the path addresses it by digest.
fn path_manifest_digest(path: &str) -> Option<String> {
    if !path.contains("/manifests/") {
        return None;
    }
    let last = path.rsplit('/').next()?;
    last.starts_with("sha256:").then(|| last.to_owned())
}

/// Lowercase hex encoding of the SHA-256 of `bytes`.
fn hex(bytes: &[u8]) -> String {
    oci::digest::sha256_hex(bytes)
}
