//! Parsing and validation of socket declarations from service files.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

const DEFAULT_SOCKET_MODE: u32 = 0o666;
const DEFAULT_DIRECTORY_MODE: u32 = 0o755;
const MAX_SOCKET_PATH_LEN: usize = 107;
const SERVICES_DIR: &str = "/run/services";
const RESERVED_FILE_NAMES: [&str; 2] = ["granola.sock", "granola-notify.sock"];

/// A socket a service asks granola to bind and pass at startup.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SocketDeclaration {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    #[serde(default)]
    pub(crate) mode: Option<String>,
    #[serde(default)]
    pub(crate) directory_mode: Option<String>,
}

impl SocketDeclaration {
    /// Returns the socket mode and parent directory mode as numeric permission bits.
    ///
    /// # Errors
    ///
    /// Returns an error when either configured value is not a valid octal mode.
    pub(crate) fn modes(&self) -> Result<(u32, u32)> {
        let socket = parse_mode(self.mode.as_deref(), DEFAULT_SOCKET_MODE)
            .with_context(|| format!("invalid mode for socket `{}`", self.name))?;
        let directory = parse_mode(self.directory_mode.as_deref(), DEFAULT_DIRECTORY_MODE)
            .with_context(|| format!("invalid directory_mode for socket `{}`", self.name))?;

        Ok((socket, directory))
    }
}

/// Validates the socket declarations of one service.
pub(crate) fn validate(service: &str, declarations: &[SocketDeclaration]) -> Result<()> {
    let mut names = HashSet::new();
    let mut paths = HashSet::new();
    for declaration in declarations {
        validate_name(service, &declaration.name)?;
        if !names.insert(declaration.name.as_str()) {
            bail!(
                "service `{service}` declares duplicate socket name `{}`",
                declaration.name
            );
        }
        validate_path(service, declaration)?;
        if !paths.insert(declaration.path.as_path()) {
            bail!(
                "service `{service}` declares duplicate socket path `{}`",
                declaration.path.display()
            );
        }
        declaration
            .modes()
            .with_context(|| format!("service `{service}` socket `{}`", declaration.name))?;
    }

    Ok(())
}

/// Rejects the same socket path being declared by more than one service.
pub(crate) fn validate_unique_paths<'a>(
    services: impl IntoIterator<Item = (&'a str, &'a [SocketDeclaration])>,
) -> Result<()> {
    let mut owners: HashMap<&Path, &str> = HashMap::new();
    for (service, declarations) in services {
        for declaration in declarations {
            claim_path(&mut owners, service, declaration)?;
        }
    }

    Ok(())
}

/// Rejects socket declarations that target reserved granola paths inside `services_dir`.
pub(crate) fn validate_reserved<'a>(
    services_dir: &Path,
    services: impl IntoIterator<Item = (&'a str, &'a [SocketDeclaration])>,
) -> Result<()> {
    for (service, declarations) in services {
        validate_service_reserved(service, declarations, services_dir)?;
    }

    Ok(())
}

fn claim_path<'a>(
    owners: &mut HashMap<&'a Path, &'a str>,
    service: &'a str,
    declaration: &'a SocketDeclaration,
) -> Result<()> {
    validate_path(service, declaration)?;
    let path = declaration.path.as_path();
    let Some(previous) = owners.insert(path, service) else {
        return Ok(());
    };
    bail!(
        "socket path `{}` is declared by both `{previous}` and `{service}`",
        path.display()
    );
}

fn validate_name(service: &str, name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("service `{service}` declares a socket with an empty name");
    }
    let valid = name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if !valid {
        bail!(
            "service `{service}` socket name `{name}` must contain only ASCII letters, digits, `_` and `-`"
        );
    }

    Ok(())
}

fn validate_path(service: &str, declaration: &SocketDeclaration) -> Result<()> {
    let name = &declaration.name;
    let path = declaration.path.as_path();
    let bytes = path.as_os_str().as_bytes();
    if bytes.contains(&0) {
        bail!("service `{service}` socket `{name}` path contains a NUL byte");
    }
    if !path.is_absolute() {
        bail!(
            "service `{service}` socket `{name}` path must be absolute: {}",
            path.display()
        );
    }
    if !is_canonical(bytes) {
        bail!(
            "service `{service}` socket `{name}` path must be canonical: {}",
            path.display()
        );
    }
    if bytes.len() > MAX_SOCKET_PATH_LEN {
        bail!(
            "service `{service}` socket `{name}` path exceeds the Unix socket path limit: {}",
            path.display()
        );
    }
    if is_reserved_in(Path::new(SERVICES_DIR), path) {
        bail!(
            "service `{service}` socket `{name}` path is reserved for granola: {}",
            path.display()
        );
    }

    Ok(())
}

fn validate_service_reserved(
    service: &str,
    declarations: &[SocketDeclaration],
    services_dir: &Path,
) -> Result<()> {
    for declaration in declarations {
        if is_reserved_in(services_dir, declaration.path.as_path()) {
            bail!(
                "service `{service}` socket `{}` path is reserved for granola: {}",
                declaration.name,
                declaration.path.display()
            );
        }
    }

    Ok(())
}

fn is_canonical(bytes: &[u8]) -> bool {
    let mut segments = bytes.split(|&byte| byte == b'/');
    if !matches!(segments.next(), Some(segment) if segment.is_empty()) {
        return false;
    }

    segments.all(|segment| !segment.is_empty() && segment != b"." && segment != b"..")
}

fn is_reserved_in(services_dir: &Path, path: &Path) -> bool {
    if path.parent() != Some(services_dir) {
        return false;
    }
    let Some(name) = path.file_name() else {
        return false;
    };

    RESERVED_FILE_NAMES
        .iter()
        .any(|reserved| name == OsStr::new(reserved))
}

fn parse_mode(raw: Option<&str>, default: u32) -> Result<u32> {
    let Some(text) = raw else {
        return Ok(default);
    };
    if text.is_empty() || !text.bytes().all(|byte| matches!(byte, b'0'..=b'7')) {
        bail!("`{text}` is not an octal permission mode");
    }
    let mode = u32::from_str_radix(text, 8)
        .with_context(|| format!("`{text}` is not an octal permission mode"))?;
    if mode > 0o7777 {
        bail!("`{text}` exceeds permission mode 07777");
    }

    Ok(mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct ServiceDocument {
        #[serde(default)]
        socket: Vec<SocketDeclaration>,
    }

    fn declaration(name: &str, path: &str) -> SocketDeclaration {
        SocketDeclaration {
            name: name.to_owned(),
            path: PathBuf::from(path),
            mode: None,
            directory_mode: None,
        }
    }

    #[test]
    fn parses_multiple_socket_declarations() {
        // ARRANGE
        let document = r#"
name = "api"
path = "/run/services/api.sock"

[[socket]]
name = "http"
path = "/run/services/http.sock"
mode = "0600"
directory_mode = "0700"

[[socket]]
name = "admin"
path = "/run/services/admin.sock"
"#;

        // ACT
        let parsed = toml::from_str::<ServiceDocument>(document).unwrap();

        // ASSERT
        assert_eq!(parsed.socket.len(), 2);
        assert_eq!(parsed.socket[0].name, "http");
        assert_eq!(parsed.socket[0].modes().unwrap(), (0o600, 0o700));
        assert_eq!(parsed.socket[1].name, "admin");
        assert_eq!(parsed.socket[1].modes().unwrap(), (0o666, 0o755));
    }

    #[test]
    fn accepts_defaults_and_explicit_modes() {
        // ARRANGE
        let declaration = declaration("api", "/run/services/api.sock");

        // ACT
        let modes = declaration.modes().unwrap();

        // ASSERT
        assert_eq!(modes, (0o666, 0o755));
    }

    #[test]
    fn rejects_empty_socket_name() {
        // ARRANGE
        let declarations = [declaration("", "/run/services/api.sock")];

        // ACT
        let error = validate("api", &declarations).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("empty name"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_socket_names_with_colon_whitespace_or_symbols() {
        // ARRANGE
        let names = ["api:admin", "api admin", "api/admin", "ápi"];

        // ACT
        let outcomes: Vec<_> = names
            .iter()
            .map(|name| validate("api", &[declaration(name, "/run/services/api.sock")]))
            .collect();

        // ASSERT
        for (name, outcome) in names.iter().zip(outcomes) {
            assert!(outcome.is_err(), "socket name `{name}` was accepted");
        }
    }

    #[test]
    fn rejects_relative_socket_path() {
        // ARRANGE
        let declarations = [declaration("api", "run/services/api.sock")];

        // ACT
        let error = validate("api", &declarations).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("absolute"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_nul_in_socket_path() {
        // ARRANGE
        let path = PathBuf::from("/run/services/").join(OsStr::from_bytes(b"api\0.sock"));
        let declaration = SocketDeclaration {
            name: "api".to_owned(),
            path,
            mode: None,
            directory_mode: None,
        };

        // ACT
        let error = validate("api", &[declaration]).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("NUL"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_socket_path_at_the_unix_limit() {
        // ARRANGE
        let path = format!("/{}", "a".repeat(MAX_SOCKET_PATH_LEN));
        let declarations = [declaration("api", &path)];

        // ACT
        let error = validate("api", &declarations).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("path limit"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn accepts_socket_path_at_the_maximum_length() {
        // ARRANGE
        let path = format!("/{}", "a".repeat(MAX_SOCKET_PATH_LEN - 1));
        let declarations = [declaration("api", &path)];

        // ACT
        let result = validate("api", &declarations);

        // ASSERT
        assert!(
            result.is_ok(),
            "maximum length path was rejected: {result:?}"
        );
    }

    #[test]
    fn rejects_reserved_granola_paths() {
        // ARRANGE
        let paths = [
            "/run/services/granola.sock",
            "/run/services/granola-notify.sock",
        ];

        // ACT
        let outcomes: Vec<_> = paths
            .iter()
            .map(|path| validate("api", &[declaration("api", path)]))
            .collect();

        // ASSERT
        for (path, outcome) in paths.iter().zip(outcomes) {
            assert!(
                outcome.unwrap_err().to_string().contains("reserved"),
                "reserved path {path} was accepted"
            );
        }
    }

    #[test]
    fn rejects_invalid_octal_modes() {
        // ARRANGE
        let raw_modes = ["08", "0x10", "abc", "", "10000"];

        // ACT
        let outcomes: Vec<_> = raw_modes
            .iter()
            .map(|raw| {
                let mut declaration = declaration("api", "/run/services/api.sock");
                declaration.mode = Some((*raw).to_owned());
                validate("api", &[declaration])
            })
            .collect();

        // ASSERT
        for (raw, outcome) in raw_modes.iter().zip(outcomes) {
            assert!(outcome.is_err(), "invalid octal mode `{raw}` was accepted");
        }
    }

    #[test]
    fn rejects_invalid_octal_directory_modes() {
        // ARRANGE
        let mut declaration = declaration("api", "/run/services/api.sock");
        declaration.directory_mode = Some("0788".to_owned());

        // ACT
        let error = validate("api", &[declaration]).unwrap_err();

        // ASSERT
        let message = format!("{error:#}");
        assert!(message.contains("octal"), "unexpected error: {message}");
    }

    #[test]
    fn rejects_duplicate_socket_names_within_a_service() {
        // ARRANGE
        let declarations = [
            declaration("api", "/run/services/api.sock"),
            declaration("api", "/run/services/api-admin.sock"),
        ];

        // ACT
        let error = validate("api", &declarations).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("duplicate socket name `api`"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_duplicate_socket_paths_within_a_service() {
        // ARRANGE
        let declarations = [
            declaration("api", "/run/services/api.sock"),
            declaration("admin", "/run/services/api.sock"),
        ];

        // ACT
        let error = validate("api", &declarations).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("duplicate socket path"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_duplicate_socket_path_across_services_naming_both() {
        // ARRANGE
        let services = [
            (
                "provisiond",
                vec![declaration("api", "/run/services/shared.sock")],
            ),
            (
                "workloadd",
                vec![declaration("api", "/run/services/shared.sock")],
            ),
        ];

        // ACT
        let error =
            validate_unique_paths(services.iter().map(|entry| (entry.0, entry.1.as_slice())))
                .unwrap_err();

        // ASSERT
        let message = error.to_string();
        assert!(
            message.contains("provisiond"),
            "missing first service: {message}"
        );
        assert!(
            message.contains("workloadd"),
            "missing second service: {message}"
        );
    }

    #[test]
    fn rejects_unknown_socket_fields() {
        // ARRANGE
        let documents = [
            r#"
[[socket]]
name = "api"
path = "/run/services/api.sock"
directory-mode = "0700"
"#,
            r#"
[[socket]]
name = "api"
path = "/run/services/api.sock"
mod = "0600"
"#,
        ];

        // ACT
        let outcomes: Vec<_> = documents
            .iter()
            .map(|document| toml::from_str::<ServiceDocument>(document))
            .collect();

        // ASSERT
        for (document, outcome) in documents.iter().zip(outcomes) {
            let error = outcome.expect_err("unknown field must be rejected");
            assert!(
                error.to_string().contains("unknown field"),
                "unexpected error for {document}: {error}"
            );
        }
    }

    #[test]
    fn rejects_non_canonical_socket_paths() {
        // ARRANGE
        let paths = [
            "/run/services/./api.sock",
            "/run/services/../services/api.sock",
            "/run/services//api.sock",
            "/run/services/api.sock/",
        ];

        // ACT
        let outcomes: Vec<_> = paths
            .iter()
            .map(|path| validate("api", &[declaration("api", path)]))
            .collect();

        // ASSERT
        for (path, outcome) in paths.iter().zip(outcomes) {
            let error = outcome.expect_err("non-canonical path must be rejected");
            assert!(
                error.to_string().contains("canonical"),
                "unexpected error for {path}: {error}"
            );
        }
    }

    #[test]
    fn rejects_non_canonical_spellings_of_reserved_paths() {
        // ARRANGE
        let paths = [
            "/run/services/./granola.sock",
            "/run/services/../services/granola.sock",
            "/run/services//granola-notify.sock",
            "/run/services/granola-notify.sock/",
        ];

        // ACT
        let outcomes: Vec<_> = paths
            .iter()
            .map(|path| validate("api", &[declaration("api", path)]))
            .collect();

        // ASSERT
        for (path, outcome) in paths.iter().zip(outcomes) {
            let error = outcome.expect_err("reserved path spelling must be rejected");
            assert!(
                error.to_string().contains("canonical"),
                "unexpected error for {path}: {error}"
            );
        }
    }

    #[test]
    fn rejects_non_canonical_duplicate_path_spellings() {
        // ARRANGE
        let services = [
            (
                "provisiond",
                vec![declaration("api", "/run/services/shared.sock")],
            ),
            (
                "workloadd",
                vec![declaration("api", "/run/services/./shared.sock")],
            ),
        ];

        // ACT
        let error =
            validate_unique_paths(services.iter().map(|entry| (entry.0, entry.1.as_slice())))
                .unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("canonical"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_reserved_paths_in_a_custom_services_dir() {
        // ARRANGE
        let services_dir = Path::new("/srv/granola");
        let services = [
            ("api", vec![declaration("api", "/srv/granola/granola.sock")]),
            (
                "notify",
                vec![declaration("api", "/srv/granola/granola-notify.sock")],
            ),
        ];

        // ACT
        let outcomes: Vec<_> = services
            .iter()
            .map(|entry| validate_reserved(services_dir, [(entry.0, entry.1.as_slice())]))
            .collect();

        // ASSERT
        for outcome in outcomes {
            assert!(
                outcome.unwrap_err().to_string().contains("reserved"),
                "custom reserved path was accepted"
            );
        }
    }
}
