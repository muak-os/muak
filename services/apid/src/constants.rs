//! Static configuration constants for paths and backend routing.

use alloc::borrow::Cow;

use api::route::Service;

/// Certificate paths.
pub const CA_CERT_PATH: &str = "/run/state/secrets/ca.crt";
/// Path to the server TLS certificate.
pub const SERVER_CERT_PATH: &str = "/run/state/secrets/server.crt";
/// Path to the server TLS private key.
pub const SERVER_KEY_PATH: &str = "/run/state/secrets/server.key";

/// Backend socket paths.
pub const WORKLOADD_SOCKET: &str = "/run/services/workloadd.sock";
/// Path to the authd service UNIX socket.
pub const AUTHD_SOCKET: &str = "/run/services/authd.sock";
/// Path to the granola service UNIX socket.
pub const GRANOLA_SOCKET: &str = "/run/services/granola.sock";
/// Path to the provisiond service UNIX socket.
pub const PROVISIOND_SOCKET: &str = "/run/services/provisiond.sock";
/// Path to the powerd service UNIX socket.
pub const POWERD_SOCKET: &str = "/run/services/powerd.sock";

/// Typed backend slot behind the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Logs and service state backend.
    Granola,
    /// Provisioning, security, and version backend.
    Provisiond,
    /// Virtual machine backend.
    Workloadd,
    /// Authentication backend.
    Authd,
    /// Power backend.
    Powerd,
}

impl Backend {
    /// Number of backend slots tracked by the pool.
    pub const COUNT: usize = 5;

    /// All backend slots in index order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Granola,
        Self::Provisiond,
        Self::Workloadd,
        Self::Authd,
        Self::Powerd,
    ];

    /// Maps an API route service to its backend slot.
    #[must_use = "callers need the backend slot for the matched service"]
    pub const fn for_service(service: Service) -> Self {
        match service {
            Service::Auth => Self::Authd,
            Service::Power => Self::Powerd,
            Service::Provision | Service::Security | Service::Version => Self::Provisiond,
            Service::Log | Service::ServiceState => Self::Granola,
            Service::Vm => Self::Workloadd,
        }
    }

    /// Returns the production UNIX socket path for this backend.
    #[must_use = "callers need the socket path to reach the backend"]
    pub const fn default_socket(self) -> &'static str {
        match self {
            Self::Granola => GRANOLA_SOCKET,
            Self::Provisiond => PROVISIOND_SOCKET,
            Self::Workloadd => WORKLOADD_SOCKET,
            Self::Authd => AUTHD_SOCKET,
            Self::Powerd => POWERD_SOCKET,
        }
    }

    /// Returns the fixed pool slot index for this backend.
    #[must_use = "callers need the index to select the backend slot"]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Granola => 0,
            Self::Provisiond => 1,
            Self::Workloadd => 2,
            Self::Authd => 3,
            Self::Powerd => 4,
        }
    }
}

/// Backend UNIX socket configuration with production defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketPaths {
    granola: Cow<'static, str>,
    provisiond: Cow<'static, str>,
    workloadd: Cow<'static, str>,
    authd: Cow<'static, str>,
    powerd: Cow<'static, str>,
}

impl Default for SocketPaths {
    fn default() -> Self {
        Self {
            granola: Cow::Borrowed(GRANOLA_SOCKET),
            provisiond: Cow::Borrowed(PROVISIOND_SOCKET),
            workloadd: Cow::Borrowed(WORKLOADD_SOCKET),
            authd: Cow::Borrowed(AUTHD_SOCKET),
            powerd: Cow::Borrowed(POWERD_SOCKET),
        }
    }
}

impl SocketPaths {
    /// Creates socket paths using the production defaults.
    #[must_use = "dropping it discards the socket configuration"]
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the socket path for the given backend slot.
    #[must_use = "the builder returns the updated socket configuration"]
    pub fn with_socket(mut self, backend: Backend, path: &str) -> Self {
        let path = Cow::Owned(path.to_owned());
        match backend {
            Backend::Granola => self.granola = path,
            Backend::Provisiond => self.provisiond = path,
            Backend::Workloadd => self.workloadd = path,
            Backend::Authd => self.authd = path,
            Backend::Powerd => self.powerd = path,
        }

        self
    }

    /// Returns the configured socket path for the given backend slot.
    #[must_use = "callers need the configured socket path"]
    pub fn socket(&self, backend: Backend) -> &str {
        match backend {
            Backend::Granola => &self.granola,
            Backend::Provisiond => &self.provisiond,
            Backend::Workloadd => &self.workloadd,
            Backend::Authd => &self.authd,
            Backend::Powerd => &self.powerd,
        }
    }
}

#[cfg(test)]
mod tests {
    use api::route::{ALL, Service};

    use super::*;

    const SERVICES: [Service; 8] = [
        Service::Auth,
        Service::Power,
        Service::Provision,
        Service::Security,
        Service::Version,
        Service::Log,
        Service::ServiceState,
        Service::Vm,
    ];

    #[test]
    fn backend_for_service_maps_every_service_to_expected_slot() {
        // ARRANGE
        let expected = [
            (Service::Auth, Backend::Authd),
            (Service::Power, Backend::Powerd),
            (Service::Provision, Backend::Provisiond),
            (Service::Security, Backend::Provisiond),
            (Service::Version, Backend::Provisiond),
            (Service::Log, Backend::Granola),
            (Service::ServiceState, Backend::Granola),
            (Service::Vm, Backend::Workloadd),
        ];

        // ACT & ASSERT
        for (service, backend) in expected {
            assert_eq!(Backend::for_service(service), backend);
        }
        assert_eq!(SERVICES.len(), expected.len());
    }

    #[test]
    fn backend_for_service_covers_every_route() {
        // ARRANGE
        let all_mapped = ALL.iter().all(|route| SERVICES.contains(&route.service));

        // ACT & ASSERT
        assert!(all_mapped);
    }

    #[test]
    fn socket_paths_default_to_production_sockets() {
        // ARRANGE
        let paths = SocketPaths::new();

        // ACT & ASSERT
        assert_eq!(paths.socket(Backend::Granola), GRANOLA_SOCKET);
        assert_eq!(paths.socket(Backend::Provisiond), PROVISIOND_SOCKET);
        assert_eq!(paths.socket(Backend::Workloadd), WORKLOADD_SOCKET);
        assert_eq!(paths.socket(Backend::Authd), AUTHD_SOCKET);
        assert_eq!(paths.socket(Backend::Powerd), POWERD_SOCKET);
        assert_eq!(paths, SocketPaths::default());
    }

    #[test]
    fn socket_paths_override_only_the_selected_backend() {
        // ARRANGE
        let overridden = "/tmp/overridden-granola.sock";

        // ACT
        let paths = SocketPaths::default().with_socket(Backend::Granola, overridden);

        // ASSERT
        assert_eq!(paths.socket(Backend::Granola), overridden);
        assert_eq!(paths.socket(Backend::Provisiond), PROVISIOND_SOCKET);
        assert_eq!(paths.socket(Backend::Workloadd), WORKLOADD_SOCKET);
        assert_eq!(paths.socket(Backend::Authd), AUTHD_SOCKET);
        assert_eq!(paths.socket(Backend::Powerd), POWERD_SOCKET);
    }

    #[test]
    fn socket_paths_override_powerd_socket() {
        // ARRANGE
        let overridden = "/tmp/overridden-powerd.sock";

        // ACT
        let paths = SocketPaths::default().with_socket(Backend::Powerd, overridden);

        // ASSERT
        assert_eq!(paths.socket(Backend::Powerd), overridden);
        assert_eq!(paths.socket(Backend::Granola), GRANOLA_SOCKET);
        assert_eq!(paths.socket(Backend::Provisiond), PROVISIOND_SOCKET);
        assert_eq!(paths.socket(Backend::Workloadd), WORKLOADD_SOCKET);
        assert_eq!(paths.socket(Backend::Authd), AUTHD_SOCKET);
    }

    #[test]
    fn backend_indices_are_unique_and_cover_the_slot_count() {
        // ARRANGE
        let mut indices: Vec<usize> = Backend::ALL.iter().map(|slot| slot.index()).collect();
        indices.sort_unstable();

        // ACT & ASSERT
        assert_eq!(indices, (0..Backend::COUNT).collect::<Vec<_>>());
    }

    #[test]
    fn default_sockets_match_backend_slots() {
        // ARRANGE
        let expected = [
            (Backend::Granola, GRANOLA_SOCKET),
            (Backend::Provisiond, PROVISIOND_SOCKET),
            (Backend::Workloadd, WORKLOADD_SOCKET),
            (Backend::Authd, AUTHD_SOCKET),
            (Backend::Powerd, POWERD_SOCKET),
        ];

        // ACT & ASSERT
        for (backend, socket) in expected {
            assert_eq!(backend.default_socket(), socket);
        }
    }
}
