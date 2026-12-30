//! Validation of socket declarations from service files.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail};

use super::parse::Declaration;

const MAX_SOCKET_PATH_LEN: usize = 107;
const RESERVED_FILE_NAMES: [&str; 2] = ["granola.sock", "granola-notify.sock"];

/// A socket path claimed by more than one service.
pub(crate) struct Conflict<'a> {
    pub(crate) path: &'a Path,
    pub(crate) services: Vec<&'a str>,
}

/// Validates the socket declarations of one service.
pub(crate) fn validate(service: &str, declarations: &[Declaration]) -> Result<()> {
    let mut names = HashSet::new();
    let mut paths = HashSet::new();
    for declaration in declarations {
        name(service, &declaration.name)?;
        if !names.insert(declaration.name.as_str()) {
            bail!(
                "service `{service}` declares duplicate socket name `{}`",
                declaration.name
            );
        }
        path(service, declaration)?;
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

/// Rejects socket declarations that target reserved granola paths inside `services_dir`.
pub(crate) fn validate_reserved<'a>(
    services_dir: &Path,
    services: impl IntoIterator<Item = (&'a str, &'a [Declaration])>,
) -> Result<()> {
    for (service, declarations) in services {
        service_reserved(service, declarations, services_dir)?;
    }

    Ok(())
}

/// Finds socket paths claimed by more than one service, with every owner.
pub(crate) fn conflicts<'a>(
    services: impl IntoIterator<Item = (&'a str, &'a [Declaration])>,
) -> Vec<Conflict<'a>> {
    let mut owners: HashMap<&'a Path, Vec<&'a str>> = HashMap::new();
    for (service, declarations) in services {
        for declaration in declarations {
            owners
                .entry(declaration.path.as_path())
                .or_default()
                .push(service);
        }
    }
    let mut conflicts: Vec<_> = owners
        .into_iter()
        .filter_map(|(path, mut services)| {
            services.sort_unstable();
            services.dedup();
            (services.len() > 1).then_some(Conflict { path, services })
        })
        .collect();
    conflicts.sort_by_key(|conflict| conflict.path);
    conflicts
}

fn name(service: &str, name: &str) -> Result<()> {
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

fn path(service: &str, declaration: &Declaration) -> Result<()> {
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

    Ok(())
}

fn service_reserved(
    service: &str,
    declarations: &[Declaration],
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn declaration(name: &str, path: &str) -> Declaration {
        Declaration {
            name: name.to_owned(),
            path: PathBuf::from(path),
            mode: None,
            directory_mode: None,
        }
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
    fn rejects_invalid_mode_with_service_and_socket_context() {
        // ARRANGE
        let mut declaration = declaration("admin", "/run/services/admin.sock");
        declaration.mode = Some("0888".to_owned());

        // ACT
        let error = validate("api", &[declaration]).unwrap_err();

        // ASSERT
        let message = format!("{error:#}");
        assert!(
            message.contains("service `api` socket `admin`"),
            "missing service and socket context: {message}"
        );
        assert!(
            message.contains("invalid mode for socket `admin`"),
            "missing invalid mode context: {message}"
        );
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
        let declaration = Declaration {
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
    fn accepts_reserved_paths_in_declaration_shape() {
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
                outcome.is_ok(),
                "reserved path {path} must pass declaration validation: {outcome:?}"
            );
        }
    }

    #[test]
    fn rejects_reserved_granola_paths_in_the_default_services_dir() {
        // ARRANGE
        let services_dir = Path::new("/run/services");
        let services = [
            (
                "api",
                vec![declaration("api", "/run/services/granola.sock")],
            ),
            (
                "notify",
                vec![declaration("api", "/run/services/granola-notify.sock")],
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
                "default reserved path was accepted"
            );
        }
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
    fn reports_duplicate_socket_path_across_services_naming_both() {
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
            (
                "other",
                vec![declaration("api", "/run/services/other.sock")],
            ),
        ];

        // ACT
        let conflicts = conflicts(services.iter().map(|entry| (entry.0, entry.1.as_slice())));

        // ASSERT
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].path, Path::new("/run/services/shared.sock"));
        assert_eq!(conflicts[0].services, vec!["provisiond", "workloadd"]);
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
    fn rejects_reserved_paths_in_a_custom_services_dir() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let services_dir = dir.path();
        let reserved = services_dir.join("granola.sock");
        let notify = services_dir.join("granola-notify.sock");
        let declarations = [
            declaration("api", reserved.to_str().expect("utf8 path")),
            declaration("api", notify.to_str().expect("utf8 path")),
        ];

        // ACT
        let outcomes: Vec<_> = declarations
            .iter()
            .map(|entry| validate_reserved(services_dir, [("api", core::slice::from_ref(entry))]))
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
