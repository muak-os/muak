//! Per-service runtime assets prepared before supervision starts.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context as _, Result, bail};

use crate::confinement::Sandbox;
use crate::socket::bind::{self, Bound};
use crate::socket::parse::Declaration;
use crate::socket::validate;

#[derive(Debug)]
pub(super) struct Assets {
    pub(super) sandbox: Option<Sandbox>,
    pub(super) sockets: Vec<Bound>,
}

#[derive(Debug)]
pub(super) struct Binding {
    pub(super) assets: HashMap<String, Assets>,
    pub(super) failed: Vec<String>,
}

pub(super) fn bind<'a>(
    services_dir: &Path,
    sandboxes: &mut HashMap<String, Sandbox>,
    declarations: &mut HashMap<String, Vec<Declaration>>,
    names: impl Iterator<Item = &'a str>,
) -> Result<Binding> {
    let mut assets = HashMap::new();
    let mut failed = Vec::new();
    let mut seen = HashSet::new();
    for name in names {
        if !seen.insert(name) {
            cleanup_assets(assets);
            bail!("duplicate service name `{name}`");
        }
        let sandbox = sandboxes.remove(name);
        let declared = declarations.remove(name).unwrap_or_default();
        if let Err(error) = validate::validate_reserved(services_dir, [(name, declared.as_slice())])
        {
            kmsg::error!("Refusing service `{name}`: {error:#}");
            failed.push(name.to_owned());
            continue;
        }
        match bind_declared(name, declared) {
            Ok(sockets) => {
                assets.insert(name.to_owned(), Assets { sandbox, sockets });
            }
            Err(error) => {
                kmsg::error!("Refusing service `{name}`: {error:#}");
                failed.push(name.to_owned());
            }
        }
    }

    Ok(Binding { assets, failed })
}

fn bind_declared(service: &str, declarations: Vec<Declaration>) -> Result<Vec<Bound>> {
    let mut sockets = Vec::with_capacity(declarations.len());
    for declaration in declarations {
        let socket = match bind::bind(declaration)
            .with_context(|| format!("Failed to bind socket for service `{service}`"))
        {
            Ok(socket) => socket,
            Err(error) => {
                cleanup(sockets);
                return Err(error);
            }
        };
        kmsg::info!(
            "Bound socket `{}` at {} for {service}",
            socket.name,
            socket.path.display()
        );
        sockets.push(socket);
    }

    Ok(sockets)
}

pub(super) fn cleanup_assets(assets: HashMap<String, Assets>) {
    cleanup(assets.into_values().flat_map(|assets| assets.sockets));
}

fn cleanup(sockets: impl IntoIterator<Item = Bound>) {
    for socket in sockets {
        bind::remove_created(&socket.path);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn declaration(path: PathBuf) -> Declaration {
        Declaration {
            name: "api".to_owned(),
            path,
            mode: None,
            directory_mode: None,
        }
    }

    #[test]
    fn bind_attaches_declared_sockets_to_their_service() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("svc.sock");
        let mut sandboxes = HashMap::new();
        let mut declarations = HashMap::from([("svc".to_owned(), vec![declaration(path.clone())])]);

        // ACT
        let binding = bind(
            dir.path(),
            &mut sandboxes,
            &mut declarations,
            ["svc"].into_iter(),
        )
        .expect("bind succeeds");

        // ASSERT
        assert_eq!(binding.failed, Vec::<String>::new());
        let mut assets = binding.assets;
        let assets = assets.remove("svc").expect("service assets");
        assert_eq!(assets.sockets.len(), 1);
        assert_eq!(assets.sockets[0].name, "api");
        assert_eq!(assets.sockets[0].path, path);
        assert!(path.exists());
    }

    #[test]
    fn bind_leaves_services_without_declarations_empty() {
        // ARRANGE
        let mut sandboxes = HashMap::new();
        let mut declarations = HashMap::new();

        // ACT
        let binding = bind(
            Path::new("/run/services"),
            &mut sandboxes,
            &mut declarations,
            ["svc"].into_iter(),
        )
        .expect("bind succeeds");

        // ASSERT
        assert_eq!(binding.failed, Vec::<String>::new());
        assert!(binding.assets["svc"].sockets.is_empty());
    }

    #[test]
    fn bind_skips_failed_service_and_keeps_successful_one() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let bad_path = dir.path().join("svc.sock");
        std::fs::write(&bad_path, b"keep").unwrap();
        let good_path = dir.path().join("good.sock");
        let mut sandboxes = HashMap::new();
        let mut declarations = HashMap::from([
            ("svc".to_owned(), vec![declaration(bad_path.clone())]),
            ("good".to_owned(), vec![declaration(good_path.clone())]),
        ]);

        // ACT
        let binding = bind(
            dir.path(),
            &mut sandboxes,
            &mut declarations,
            ["svc", "good"].into_iter(),
        )
        .expect("bind succeeds");

        // ASSERT
        assert_eq!(binding.failed, vec!["svc"]);
        assert!(!binding.assets.contains_key("svc"));
        assert!(binding.assets.contains_key("good"));
        assert_eq!(std::fs::read(&bad_path).unwrap(), b"keep");
        assert!(good_path.exists());
    }

    #[test]
    fn bind_skips_service_with_reserved_socket_path() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let reserved = dir.path().join("granola.sock");
        let good_path = dir.path().join("good.sock");
        let mut sandboxes = HashMap::new();
        let mut declarations = HashMap::from([
            ("svc".to_owned(), vec![declaration(reserved.clone())]),
            ("good".to_owned(), vec![declaration(good_path.clone())]),
        ]);

        // ACT
        let binding = bind(
            dir.path(),
            &mut sandboxes,
            &mut declarations,
            ["svc", "good"].into_iter(),
        )
        .expect("bind succeeds");

        // ASSERT
        assert_eq!(binding.failed, vec!["svc"]);
        assert!(!binding.assets.contains_key("svc"));
        assert!(binding.assets.contains_key("good"));
        assert!(!reserved.exists());
        assert!(good_path.exists());
    }

    #[test]
    fn bind_rejects_duplicate_service_names_and_removes_bound_sockets() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("svc.sock");
        let mut sandboxes = HashMap::new();
        let mut declarations = HashMap::from([("svc".to_owned(), vec![declaration(path.clone())])]);

        // ACT
        let error = bind(
            dir.path(),
            &mut sandboxes,
            &mut declarations,
            ["svc", "svc"].into_iter(),
        )
        .expect_err("duplicate service names must be rejected");

        // ASSERT
        assert!(
            error.to_string().contains("duplicate service name"),
            "unexpected error: {error:#}"
        );
        assert!(
            !path.exists(),
            "socket bound before duplicate detection must be removed"
        );
    }

    #[test]
    fn bind_declared_reports_service_and_reason_for_failed_socket() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("svc.sock");
        std::fs::write(&path, b"keep").unwrap();

        // ACT
        let error = bind_declared("svc", vec![declaration(path)])
            .expect_err("bind must fail for a non-socket path");

        // ASSERT
        let message = format!("{error:#}");
        assert!(
            message.contains("service `svc`"),
            "missing service context: {message}"
        );
        assert!(
            message.contains("not a UNIX socket"),
            "missing reason: {message}"
        );
    }

    #[test]
    fn bind_declared_removes_partially_bound_sockets_on_failure() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let first_path = dir.path().join("first.sock");
        let bad_path = dir.path().join("second.sock");
        std::fs::write(&bad_path, b"keep").unwrap();
        let declarations = vec![
            declaration(first_path.clone()),
            declaration(bad_path.clone()),
        ];

        // ACT
        let error = bind_declared("svc", declarations).expect_err("second bind must fail");

        // ASSERT
        let message = format!("{error:#}");
        assert!(
            message.contains("not a UNIX socket"),
            "missing reason: {message}"
        );
        assert!(
            !first_path.exists(),
            "partial socket must be removed after a later bind failure"
        );
        assert_eq!(std::fs::read(&bad_path).unwrap(), b"keep");
    }
}
