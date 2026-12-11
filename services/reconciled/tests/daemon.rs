//! Integration tests for the reconciled daemon.

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::path::{Path, PathBuf};

    use net_resource::model::LinkSpec;
    use reconcile_api::remote::Client;
    use reconcile_api::server::ServeError;
    use reconcile_core::key::{DEFAULT_NAMESPACE, Key, Kind, Name};
    use reconcile_store::store::{Selector, Store as _};
    use reconciled::service::Reconciled;
    use tempfile::TempDir;
    use tokio::task::JoinHandle;
    use tokio::time::sleep;

    const SOURCE: &str = concat!(
        "api_version = \"muak.dev/v1\"\n",
        "\n",
        "[[link]]\n",
        "name = \"muak-dummy0\"\n",
        "kind = \"dummy\"\n",
        "up = true\n",
        "mtu = 1500\n",
    );

    fn key(name: &str) -> Key {
        Key::new(
            DEFAULT_NAMESPACE,
            Kind::new("Link"),
            Name::new(name).unwrap(),
        )
    }

    fn write_resources(dir: &Path) -> PathBuf {
        let path = dir.join("resources.toml");
        std::fs::write(&path, SOURCE).unwrap();

        path
    }

    fn missing(dir: &Path) -> PathBuf {
        dir.join("resources.toml")
    }

    fn dummy_server() -> JoinHandle<Result<(), ServeError>> {
        tokio::spawn(async { Ok(()) })
    }

    fn serve(socket: PathBuf, service: &Reconciled) -> JoinHandle<Result<(), ServeError>> {
        let api = service.api();

        tokio::spawn(async move { reconcile_api::server::serve(&socket, api).await })
    }

    async fn connect(socket: &Path) -> Client {
        for _attempt in 0_u32..100_u32 {
            match Client::connect(socket).await {
                Ok(client) => return client,
                Err(_error) => sleep(Duration::from_millis(10)).await,
            }
        }

        panic!("the API socket did not appear")
    }

    #[tokio::test]
    async fn start_loads_one_link() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_resources(dir.path());

        // ACT
        let mut service = Reconciled::start(&path).unwrap();
        let store = service.store();
        let stored = store.lock().unwrap().get(&key("muak-dummy0")).unwrap();

        // ASSERT
        let view = stored.unwrap();
        assert_eq!(view.meta().generation.get(), 1);
        assert_eq!(
            view.spec().downcast_ref::<LinkSpec>().unwrap().mtu,
            Some(1500)
        );
        service.shutdown(dummy_server()).unwrap();
    }

    #[tokio::test]
    async fn api_version_without_documents_yields_an_empty_store() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("resources.toml");
        std::fs::write(&path, "api_version = \"muak.dev/v1\"\n").unwrap();

        // ACT
        let mut service = Reconciled::start(&path).unwrap();
        let store = service.store();
        let listed = store
            .lock()
            .unwrap()
            .list(Kind::new("Link"), &Selector::all())
            .unwrap();

        // ASSERT
        assert!(listed.is_empty());
        service.shutdown(dummy_server()).unwrap();
    }

    #[tokio::test]
    async fn missing_resources_yield_an_empty_store() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = missing(dir.path());

        // ACT
        let mut service = Reconciled::start(&path).unwrap();
        let store = service.store();
        let listed = store
            .lock()
            .unwrap()
            .list(Kind::new("Link"), &Selector::all())
            .unwrap();

        // ASSERT
        assert!(listed.is_empty());
        service.shutdown(dummy_server()).unwrap();
    }

    #[tokio::test]
    async fn api_serves_the_loaded_link() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_resources(dir.path());
        let socket = dir.path().join("reconciled.sock");
        let mut service = Reconciled::start(&path).unwrap();
        let server = serve(socket.clone(), &service);

        // ACT
        service.tick().unwrap();
        let client = connect(&socket).await;
        let resource = client.get("links", "muak-dummy0").await.unwrap();

        // ASSERT
        assert_eq!(resource.kind, "Link");
        assert_eq!(resource.name, "muak-dummy0");
        service.shutdown(server).unwrap();
    }
}
