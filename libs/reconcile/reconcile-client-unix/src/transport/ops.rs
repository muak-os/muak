//! Raw JSON transport adapter implementing the transport-neutral resource client trait.

use reconcile_client::ResourceClient;
use reconcile_client::error::ApiCallError;
use reconcile_client::path::{self, Target};
use reconcile_client::wire::identity::Precondition;
use serde_json::{Value, json};

use super::{ApiClient, raw, watch};
use crate::error::ClientError;
use crate::events::WatchStream;
use crate::raw::{Client, LineStream, Response};

pub(super) struct TransportAdapter<'a> {
    client: &'a mut ApiClient,
}

impl<'a> TransportAdapter<'a> {
    pub(super) const fn new(client: &'a mut ApiClient) -> Self {
        Self { client }
    }

    const fn raw_client(&mut self) -> &mut Client {
        raw(self.client)
    }
}

impl ResourceClient for TransportAdapter<'_> {
    type Error = ClientError;
    type Watch = WatchStream;

    async fn apply(&mut self, body: &[u8]) -> Result<Value, Self::Error> {
        let response = self
            .raw_client()
            .request_with_content_type("POST", "/apply", Some("application/toml"), Some(body))
            .await?;
        let response = ensure_success(response)?;

        parse_json(&response)
    }

    async fn catalog(&mut self) -> Result<Value, Self::Error> {
        let response = self.raw_client().request("GET", "/apis", None).await?;
        let response = ensure_success(response)?;

        parse_json(&response)
    }

    async fn delete_resource(
        &mut self,
        target: Target<'_>,
        pins: Option<Precondition>,
    ) -> Result<Value, Self::Error> {
        let target = match pins {
            Some(pins) => path::pins(&path::resource(target)?, pins),
            None => path::resource(target)?,
        };
        let response = self.raw_client().request("DELETE", &target, None).await?;
        let response = ensure_success(response)?;

        parse_json(&response)
    }

    async fn get_resource(
        &mut self,
        target: Target<'_>,
        columns: bool,
    ) -> Result<Value, Self::Error> {
        let target = path::get(target, columns)?;
        let response = self.raw_client().request("GET", &target, None).await?;
        let response = ensure_success(response)?;

        parse_json(&response)
    }

    async fn list_page(
        &mut self,
        api_version: &str,
        collection: &str,
        limit: usize,
        columns: bool,
        continue_token: Option<&str>,
    ) -> Result<Value, Self::Error> {
        let target = path::list(api_version, collection, limit, continue_token, columns)?;
        let response = self.raw_client().request("GET", &target, None).await?;
        let response = ensure_success(response)?;

        parse_json(&response)
    }

    async fn update_finalizers(
        &mut self,
        target: Target<'_>,
        pins: Precondition,
        finalizers: &[String],
    ) -> Result<Value, Self::Error> {
        let body = json!({"finalizers": finalizers});
        let bytes = serde_json::to_vec(&body)?;
        let target = path::pins(&path::finalizers(target)?, pins);
        let response = self
            .raw_client()
            .request("PUT", &target, Some(&bytes))
            .await?;
        let response = ensure_success(response)?;

        parse_json(&response)
    }

    async fn update_status(
        &mut self,
        target: Target<'_>,
        pins: Precondition,
        observed_generation: u64,
        status: &Value,
    ) -> Result<Value, Self::Error> {
        let body = json!({
            "observed_generation": observed_generation,
            "status": status
        });
        let bytes = serde_json::to_vec(&body)?;
        let target = path::pins(&path::status(target)?, pins);
        let response = self
            .raw_client()
            .request("PUT", &target, Some(&bytes))
            .await?;
        let response = ensure_success(response)?;

        parse_json(&response)
    }

    async fn watch(&mut self, target: Target<'_>, from: u64) -> Result<Self::Watch, Self::Error> {
        let lines = watch::open(self.client, target.api_version, target.collection, from).await?;

        Ok(WatchStream::new(lines))
    }
}

pub(super) async fn read_stream_body(lines: &mut LineStream) -> Result<String, ClientError> {
    let mut body = String::new();
    while let Some(line) = lines.next_line().await? {
        body.push_str(&line);
        body.push('\n');
    }

    Ok(body)
}

fn ensure_success(response: Response) -> Result<Response, ClientError> {
    if response.is_success() {
        return Ok(response);
    }

    Err(ClientError::Api(ApiCallError::from_response(
        response.status,
        &response.body,
    )))
}

fn parse_json(response: &Response) -> Result<Value, ClientError> {
    serde_json::from_slice(&response.body).map_err(ClientError::from)
}
