//! Watch stream opening and NDJSON event decoding.

use serde_json::Value;

use crate::error::ClientError;
use crate::path::Target;
use crate::wire::events::WatchEvent;
use crate::{ResourceClient, WatchLines};

pub(super) async fn watch<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    from: u64,
) -> Result<C::Watch, ClientError<C::Error>> {
    client
        .watch(target, from)
        .await
        .map_err(ClientError::Transport)
}

pub(super) async fn next_watch_event<W: WatchLines>(
    lines: &mut W,
) -> Result<Option<WatchEvent>, ClientError<W::Error>> {
    loop {
        let Some(line) = lines.next_line().await.map_err(ClientError::Transport)? else {
            return Ok(None);
        };
        if line.trim().is_empty() {
            continue;
        }
        let value = serde_json::from_str::<Value>(&line)
            .map_err(|error| ClientError::decode(format!("invalid watch event JSON: {error}")))?;

        return Ok(Some(WatchEvent::parse(value)?));
    }
}
