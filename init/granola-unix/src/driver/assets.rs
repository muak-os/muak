//! Per-service runtime assets prepared before supervision starts.

use std::collections::HashMap;

use anyhow::{Context as _, Result};

use crate::confinement::Sandbox;
use crate::socket::{self, BoundSocket};
use crate::socket_spec::SocketDeclaration;

#[derive(Debug)]
pub(super) struct Assets {
    pub(super) sandbox: Option<Sandbox>,
    pub(super) sockets: Vec<BoundSocket>,
}

pub(super) fn bind<'a>(
    sandboxes: &mut HashMap<String, Sandbox>,
    declarations: &mut HashMap<String, Vec<SocketDeclaration>>,
    names: impl Iterator<Item = &'a str>,
) -> Result<HashMap<String, Assets>> {
    let mut assets = HashMap::new();
    for name in names {
        let sandbox = sandboxes.remove(name);
        let declarations = declarations.remove(name).unwrap_or_default();
        let sockets = bind_declared(name, declarations)?;
        assets.insert(name.to_owned(), Assets { sandbox, sockets });
    }

    Ok(assets)
}

fn bind_declared(service: &str, declarations: Vec<SocketDeclaration>) -> Result<Vec<BoundSocket>> {
    let mut sockets = Vec::with_capacity(declarations.len());
    for declaration in declarations {
        let socket = socket::bind(declaration)
            .with_context(|| format!("Failed to bind socket for service `{service}`"))?;
        kmsg::info!(
            "Bound socket `{}` at {} for {service}",
            socket.name,
            socket.path.display()
        );
        sockets.push(socket);
    }

    Ok(sockets)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn declaration(path: PathBuf) -> SocketDeclaration {
        SocketDeclaration {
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
        let mut assets =
            bind(&mut sandboxes, &mut declarations, ["svc"].into_iter()).expect("bind succeeds");

        // ASSERT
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
        let assets =
            bind(&mut sandboxes, &mut declarations, ["svc"].into_iter()).expect("bind succeeds");

        // ASSERT
        assert!(assets["svc"].sockets.is_empty());
    }

    #[test]
    fn bind_fails_with_service_context_when_a_socket_cannot_be_bound() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("svc.sock");
        std::fs::write(&path, b"keep").unwrap();
        let mut sandboxes = HashMap::new();
        let mut declarations = HashMap::from([("svc".to_owned(), vec![declaration(path)])]);

        // ACT
        let error = bind(&mut sandboxes, &mut declarations, ["svc"].into_iter())
            .expect_err("bind must fail");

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
}
