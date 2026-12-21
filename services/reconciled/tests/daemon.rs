//! Daemon socket integration tests.

extern crate alloc;

pub mod common;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::time::Duration;

    use reconcile_api_unix::client::Client;
    use reconcile_api_unix::server::Server;
    use reconciled::{build_api, prepare_socket};
    use serde_json::json;
    use tempfile::TempDir;

    use crate::common::{
        TOML_CONTENT_TYPE, apply_body, finalizers_body, link_config, link_document, status_body,
    };

    #[tokio::test]
    async fn server_serves_catalog_and_resource_lifecycle_over_prepared_socket() {
        tokio::time::timeout(Duration::from_secs(5), serve_resource_lifecycle())
            .await
            .expect("daemon socket test timed out");
    }

    async fn serve_resource_lifecycle() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        let api = build_api(&config).unwrap();
        prepare_socket(&config.socket_path).unwrap();
        let server = Server::bind(&config.socket_path, Arc::new(api)).unwrap();
        let task = tokio::spawn(server.serve());
        let mut client = Client::connect(&config.socket_path).await.unwrap();
        let apply = apply_body(&[link_document("link0")]);
        let finalizers = finalizers_body(&["muak.dev/link"]);
        let status = status_body(1, &json!({"ready": true, "exists": true, "admin": false}));
        let resource_path = "/apis/network.muak.dev/v1alpha1/links/link0";
        let finalizers_path = format!("{resource_path}/finalizers");
        let status_path = format!("{resource_path}/status");

        // ACT
        let catalog = client.request("GET", "/apis", None).await.unwrap();
        let applied = client
            .request_with_content_type("POST", "/apply", Some(TOML_CONTENT_TYPE), Some(&apply))
            .await
            .unwrap();
        let finalized = client
            .request("PUT", &finalizers_path, Some(&finalizers))
            .await
            .unwrap();
        let status_updated = client
            .request("PUT", &status_path, Some(&status))
            .await
            .unwrap();
        let fetched = client
            .request("GET", &format!("{resource_path}?columns=1"), None)
            .await
            .unwrap();
        let deleted = client.request("DELETE", resource_path, None).await.unwrap();
        let after_delete = client.request("GET", resource_path, None).await.unwrap();
        let cleared = client
            .request("PUT", &finalizers_path, Some(&finalizers_body(&[])))
            .await
            .unwrap();
        let gone = client.request("GET", resource_path, None).await.unwrap();
        task.abort();

        // ASSERT
        assert!(catalog.is_success());
        let catalog_json = catalog.json().unwrap();
        assert_eq!(catalog_json["kinds"][0]["kind"], json!("Link"));
        assert_eq!(catalog_json["kinds"][0]["plural"], json!("links"));
        assert_eq!(
            catalog_json["kinds"][0]["print_columns"],
            json!(["Ready", "Admin"])
        );
        assert!(applied.is_success());
        let applied_json = applied.json().unwrap();
        assert_eq!(applied_json["created"][0]["name"], json!("link0"));
        assert!(finalized.is_success());
        assert_eq!(finalized.json().unwrap()["resource_version"], json!(2_u64));
        assert!(status_updated.is_success());
        assert_eq!(
            status_updated.json().unwrap()["resource_version"],
            json!(3_u64)
        );
        assert!(fetched.is_success());
        let resource = fetched.json().unwrap();
        assert_eq!(resource["spec"]["up"], json!(false));
        assert_eq!(resource["status"]["ready"], json!(true));
        assert_eq!(resource["columns"][0]["name"], json!("Ready"));
        assert_eq!(resource["columns"][0]["value"], json!(true));
        assert_eq!(resource["columns"][1]["name"], json!("Admin"));
        assert_eq!(resource["columns"][1]["value"], json!(false));
        assert!(deleted.is_success());
        assert_eq!(deleted.json().unwrap()["name"], json!("link0"));
        assert!(after_delete.is_success());
        let terminating = after_delete.json().unwrap();
        assert_eq!(terminating["deletion_timestamp"], json!(7_u64));
        assert_eq!(terminating["finalizers"], json!(["muak.dev/link"]));
        assert!(cleared.is_success());
        assert_eq!(cleared.json().unwrap()["resource_version"], json!(5_u64));
        assert_eq!(gone.status, 404);
        assert!(!gone.is_success());
    }
}
