//! `apid` - API Gateway Daemon for Muak.

#![expect(
    clippy::print_stdout,
    reason = "service output is captured per service by PID 1; the logging facade is pending"
)]
#![warn(missing_docs)]

extern crate alloc;

pub mod constants;
pub mod handler;
pub mod proxy;
pub mod rbac;
pub mod server;
mod tls;

use alloc::sync::Arc;
use core::future::Future;
use core::time::Duration;

use anyhow::Result;
use config::auth::State;
use tls_server::server::Acceptor;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::{JoinError, JoinSet};

use crate::proxy::BackendPool;
use crate::server::Gateway;

/// Default listen port used when the system config is unavailable.
pub const DEFAULT_PORT: u16 = 50051;

// Maximum time shutdown waits for in-flight connections before aborting them.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Arguments parsed from command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Socket address the server listens on.
    pub listen_addr: String,
    /// Whether the server runs in maintenance mode.
    pub maintenance_mode: bool,
}

impl Args {
    /// Creates new command line arguments struct.
    #[must_use = "dropping it discards the server configuration"]
    pub const fn new(listen_addr: String, maintenance_mode: bool) -> Self {
        Self {
            listen_addr,
            maintenance_mode,
        }
    }
}

/// Parses command line arguments into an Args struct.
#[must_use = "dropping it discards the parsed arguments"]
pub fn parse_args(args: &[String]) -> Args {
    let default_listen =
        resolve_listen_addr(config::system::config().ok().map(|cfg| cfg.host.port));

    let listen_addr = args
        .iter()
        .position(|arg| arg == "--listen")
        .and_then(|idx| args.get(idx.saturating_add(1)))
        .cloned()
        .unwrap_or(default_listen);

    let maintenance_mode = args
        .iter()
        .position(|arg| arg == "--maintenance")
        .and_then(|idx| args.get(idx.saturating_add(1)))
        .is_some_and(|value| value == "true");

    Args {
        listen_addr,
        maintenance_mode,
    }
}

/// Sets up TLS configuration based on the mode.
///
/// # Errors
///
/// Returns an error if the TLS configuration cannot be loaded or generated.
pub fn setup_tls(maintenance_mode: bool) -> Result<Acceptor> {
    if maintenance_mode {
        let acceptor = tls::ephemeral_acceptor()?;
        println!("Ephemeral TLS certificates generated for maintenance mode");

        Ok(acceptor)
    } else {
        tls::load_acceptor()
    }
}

/// Runs the main loop for incoming connections.
pub async fn run<S>(
    listener: &TcpListener,
    tls_acceptor: &Acceptor,
    shutdown: S,
    maintenance_mode: bool,
) where
    S: Future<Output = ()> + Send + 'static,
{
    let pool = Arc::new(BackendPool::new());

    run_with_pool(
        listener,
        tls_acceptor,
        shutdown,
        maintenance_mode,
        pool,
        None,
    )
    .await;
}

/// Runs the main loop with an injected backend pool and optional auth state.
///
/// When `auth` is `None`, RBAC loads the configured auth state from disk.
pub async fn run_with_pool<S>(
    listener: &TcpListener,
    tls_acceptor: &Acceptor,
    shutdown: S,
    maintenance_mode: bool,
    pool: Arc<BackendPool>,
    auth: Option<State>,
) where
    S: Future<Output = ()> + Send + 'static,
{
    serve(
        listener,
        tls_acceptor,
        shutdown,
        maintenance_mode,
        pool,
        auth,
        DRAIN_TIMEOUT,
    )
    .await;
}

async fn serve<S>(
    listener: &TcpListener,
    tls_acceptor: &Acceptor,
    shutdown: S,
    maintenance_mode: bool,
    pool: Arc<BackendPool>,
    auth: Option<State>,
    drain_timeout: Duration,
) where
    S: Future<Output = ()> + Send + 'static,
{
    let gateway = Arc::new(Gateway::new(pool, maintenance_mode, auth));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let mut connections = JoinSet::new();
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => break,
            Some(result) = connections.join_next(), if !connections.is_empty() => {
                report_connection(result);
            }
            accepted = listener.accept() => match accepted {
                Ok((stream, peer_addr)) => {
                    connections.spawn(server::handle_connection(
                        Arc::clone(&gateway),
                        tls_acceptor.clone(),
                        stream,
                        peer_addr,
                        shutdown_rx.clone(),
                    ));
                }
                Err(error) => kmsg::error!("Accept error: {error}"),
            },
        }
    }

    let _sent = shutdown_tx.send(true);
    drop(shutdown_tx);
    if tokio::time::timeout(drain_timeout, drain_connections(&mut connections))
        .await
        .is_err()
    {
        connections.abort_all();
        drain_connections(&mut connections).await;
    }
}

async fn drain_connections(connections: &mut JoinSet<()>) {
    while let Some(result) = connections.join_next().await {
        report_connection(result);
    }
}

// Resolves the listen address, falling back to the default port when unset or zero.
fn resolve_listen_addr(configured_port: Option<u16>) -> String {
    let port = configured_port
        .filter(|port| *port != 0)
        .unwrap_or(DEFAULT_PORT);

    format!("0.0.0.0:{port}")
}

// Logs unexpected connection task failures, ignoring cancelled tasks.
fn report_connection(result: Result<(), JoinError>) {
    match result {
        Ok(()) => {}
        Err(error) if error.is_cancelled() => {}
        Err(error) => kmsg::error!("Connection task failed: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use api::error::ApiError;
    use api::log::Entries;
    use api::route::Method;
    use api_http::client::Client;
    use config::system::Config;
    use tls_client::client::Connector;
    use tls_client::tofu::State as TofuState;
    use tokio::net::UnixListener;
    use tokio::sync::{mpsc, oneshot};

    use super::*;
    use crate::constants::{Backend, SocketPaths};

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];

    fn parse_maintenance(args: &[&str]) -> bool {
        let owned: Vec<String> = args.iter().map(ToString::to_string).collect();

        owned
            .iter()
            .position(|arg| arg == "--maintenance")
            .and_then(|idx| owned.get(idx.saturating_add(1)))
            .is_some_and(|value| value == "true")
    }

    #[test]
    fn parse_args_maintenance_flag() {
        // ARRANGE + ACT + ASSERT
        assert!(parse_maintenance(&["--maintenance", "true"]));
    }

    #[test]
    fn parse_args_maintenance_false() {
        // ARRANGE + ACT + ASSERT
        assert!(!parse_maintenance(&["--maintenance", "false"]));
    }

    #[test]
    fn parse_args_maintenance_absent_defaults_false() {
        // ARRANGE + ACT + ASSERT
        assert!(!parse_maintenance(&["--listen", "0.0.0.0:443"]));
    }

    #[test]
    fn args_struct() {
        // ARRANGE
        let args = Args::new("127.0.0.1:8443".to_owned(), true);
        let args2 = Args::new("0.0.0.0:443".to_owned(), false);

        // ASSERT
        assert_eq!(args.listen_addr, "127.0.0.1:8443");
        assert!(args.maintenance_mode);

        assert_eq!(args2.listen_addr, "0.0.0.0:443");
        assert!(!args2.maintenance_mode);
    }

    #[test]
    fn listen_addr_uses_configured_port() {
        // ARRANGE
        let configured = Some(8443_u16);

        // ACT
        let addr = resolve_listen_addr(configured);

        // ASSERT
        assert_eq!(addr, "0.0.0.0:8443");
    }

    #[test]
    fn listen_addr_falls_back_to_default_port() {
        // ARRANGE
        let configured = None;

        // ACT
        let addr = resolve_listen_addr(configured);

        // ASSERT
        assert_eq!(addr, format!("0.0.0.0:{DEFAULT_PORT}"));
    }

    #[test]
    fn listen_addr_never_uses_port_zero() {
        // ARRANGE
        let configured = Some(0_u16);

        // ACT
        let addr = resolve_listen_addr(configured);

        // ASSERT
        assert_eq!(addr, format!("0.0.0.0:{DEFAULT_PORT}"));
        assert_ne!(DEFAULT_PORT, 0);
    }

    #[test]
    fn default_port_matches_default_config() {
        // ARRANGE

        // ACT
        let configured_port = Config::default().host.port;

        // ASSERT
        assert_eq!(configured_port, DEFAULT_PORT);
    }

    #[test]
    fn args_equality() {
        // ARRANGE
        let args1 = Args::new("127.0.0.1:8443".to_owned(), true);
        let args2 = Args::new("127.0.0.1:8443".to_owned(), true);
        let args3 = Args::new("127.0.0.1:8443".to_owned(), false);

        // ACT & ASSERT
        assert_eq!(args1, args2);
        assert_ne!(args1, args3);
    }

    async fn stall_backend(listener: UnixListener, started: mpsc::Sender<()>) {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let _sent = started.send(()).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(stream);
    }

    async fn until_shutdown(shutdown: oneshot::Receiver<()>) {
        let _received = shutdown.await;
    }

    async fn serve_with_deadline(
        listener: TcpListener,
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        shutdown: oneshot::Receiver<()>,
        drain_timeout: Duration,
    ) {
        serve(
            &listener,
            &acceptor,
            until_shutdown(shutdown),
            true,
            pool,
            None,
            drain_timeout,
        )
        .await;
    }

    async fn logs_request(mut client: Client) -> Result<Entries, ApiError> {
        let request =
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("build request");

        client
            .call::<Entries>(request, Duration::from_secs(30))
            .await
    }

    #[tokio::test]
    async fn shutdown_aborts_stalled_connection_after_drain_deadline() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let backend_path = dir.path().join("stalled.sock");
        let backend = UnixListener::bind(&backend_path).expect("bind backend");
        let (started_tx, mut started_rx) = mpsc::channel(1);
        let backend_task = tokio::spawn(stall_backend(backend, started_tx));
        let sockets = SocketPaths::default().with_socket(
            Backend::Granola,
            backend_path.to_str().expect("socket path"),
        );
        let pool = Arc::new(BackendPool::with_sockets(sockets));
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let acceptor = setup_tls(true).expect("ephemeral TLS config");
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let drain_timeout = Duration::from_millis(100);
        let server = tokio::spawn(serve_with_deadline(
            listener,
            acceptor,
            pool,
            shutdown_rx,
            drain_timeout,
        ));
        let connector = Connector::tofu(&addr, TofuState::default(), None, ALPN)
            .expect("TOFU client connector");
        let tls_stream = connector.connect().await.expect("TLS connect");
        let client = api_http::client::handshake(tls_stream, Duration::from_secs(2))
            .await
            .expect("HTTP/2 handshake");
        let call = tokio::spawn(logs_request(client));
        tokio::time::timeout(Duration::from_secs(2), started_rx.recv())
            .await
            .expect("backend connection should start")
            .expect("started signal should be sent");

        // ACT
        let started = std::time::Instant::now();
        let _sent = shutdown_tx.send(());
        tokio::time::timeout(Duration::from_secs(1), server)
            .await
            .expect("shutdown must not hang past the drain deadline")
            .expect("server task");
        let elapsed = started.elapsed();

        // ASSERT
        assert!(
            elapsed >= drain_timeout,
            "shutdown should wait for the drain deadline before aborting, elapsed: {elapsed:?}"
        );
        call.abort();
        backend_task.abort();
    }
}
