//! Static configuration constants for paths and service prefixes.

/// Certificate paths.
pub const CA_CERT_PATH: &str = "/run/state/secrets/ca.crt";
/// Path to the server TLS certificate.
pub const SERVER_CERT_PATH: &str = "/run/state/secrets/server.crt";
/// Path to the server TLS private key.
pub const SERVER_KEY_PATH: &str = "/run/state/secrets/server.key";

/// Backend socket paths.
pub const WORKLOADD_SOCKET: &str = "/run/services/workloadd.sock";
/// Path to the granola service UNIX socket.
pub const GRANOLA_SOCKET: &str = "/run/services/granola.sock";
/// Path to the provisiond service UNIX socket.
pub const PROVISIOND_SOCKET: &str = "/run/services/provisiond.sock";

/// gRPC service prefixes (used for routing to backends).
pub const VM_SERVICE_PREFIX: &str = "/muak.vm.v1.VmService/";
/// gRPC service prefix for process management.
pub const PROCESS_SERVICE_PREFIX: &str = "/muak.process.v1.ProcessService/";
/// gRPC service prefix for provisioning.
pub const PROVISION_SERVICE_PREFIX: &str = "/muak.provision.v1.ProvisionService/";
/// gRPC service prefix for authentication.
pub const AUTH_SERVICE_PREFIX: &str = "/muak.auth.v1.AuthService/";
/// gRPC service prefix for security state.
pub const SECURITY_SERVICE_PREFIX: &str = "/muak.security.v1.SecurityService/";
/// gRPC service prefix for logging.
pub const LOG_SERVICE_PREFIX: &str = "/muak.log.v1.LogService/";
/// gRPC service prefix for version information.
pub const VERSION_SERVICE_PREFIX: &str = "/muak.version.v1.VersionService/";
/// gRPC service prefix for service state.
pub const SERVICE_STATE_SERVICE_PREFIX: &str = "/muak.service.v1.ServiceStateService/";
