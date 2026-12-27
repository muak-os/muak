//! Static configuration constants for paths and backend routing.

use api::route::Service;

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

/// gRPC VM service prefix used by the legacy proxy.
pub const VM_SERVICE_PREFIX: &str = "/muak.vm.v1.VmService/";
/// gRPC provisioning service prefix used by the legacy proxy.
pub const PROVISION_SERVICE_PREFIX: &str = "/muak.provision.v1.ProvisionService/";
/// gRPC authentication service prefix used by the legacy proxy.
pub const AUTH_SERVICE_PREFIX: &str = "/muak.auth.v1.AuthService/";
/// gRPC security service prefix used by the legacy proxy.
pub const SECURITY_SERVICE_PREFIX: &str = "/muak.security.v1.SecurityService/";
/// gRPC version service prefix used by the legacy proxy.
pub const VERSION_SERVICE_PREFIX: &str = "/muak.version.v1.VersionService/";

/// Returns the backend socket that serves an API route service.
#[must_use = "callers need the backend socket for the matched service"]
pub const fn backend_socket(service: Service) -> &'static str {
    match service {
        Service::Auth | Service::Provision | Service::Security | Service::Version => {
            PROVISIOND_SOCKET
        }
        Service::Log | Service::ServiceState => GRANOLA_SOCKET,
        Service::Vm => WORKLOADD_SOCKET,
    }
}
