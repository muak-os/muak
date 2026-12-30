//! Paged listing operations over raw client calls.

use alloc::collections::{BTreeMap, BTreeSet};

use crate::ResourceClient;
use crate::error::ClientError;
use crate::path::LIST_LIMIT;
use crate::wire::response::{ListPage, ListSnapshot, parse_list_page};

pub(super) async fn list_page<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    collection: &str,
    limit: usize,
    columns: bool,
    continue_token: Option<&str>,
) -> Result<ListPage, ClientError<C::Error>> {
    let value = client
        .list_page(api_version, collection, limit, columns, continue_token)
        .await
        .map_err(ClientError::Transport)?;

    Ok(parse_list_page(&value)?)
}

pub(super) async fn list_all<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    collection: &str,
    columns: bool,
) -> Result<ListSnapshot, ClientError<C::Error>> {
    let mut items = BTreeMap::new();
    let mut seen_tokens = BTreeSet::new();
    let mut token: Option<String> = None;
    let mut snapshot_version: Option<u64> = None;

    loop {
        let page = list_page(
            client,
            api_version,
            collection,
            LIST_LIMIT,
            columns,
            token.as_deref(),
        )
        .await?;
        snapshot_version = Some(match snapshot_version {
            Some(current) => current.min(page.resource_version),
            None => page.resource_version,
        });
        items.extend(
            page.items
                .into_iter()
                .map(|resource| (resource.key(), resource)),
        );
        let Some(next) = page.continue_token.filter(|next| !next.is_empty()) else {
            return Ok(ListSnapshot {
                items,
                resource_version: snapshot_version.unwrap_or_default(),
            });
        };
        if !seen_tokens.insert(next.clone()) {
            return Err(ClientError::decode(
                "list pagination repeated continue token",
            ));
        }
        token = Some(next);
    }
}
