//! NDJSON stream of watch events.

use core::convert::Infallible;

use http_body_util::{BodyExt as _, StreamBody};
use hyper::body::{Bytes, Frame};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Response, StatusCode};
use reconcile_core::definition::Definition;
use reconcile_core::meta::ResourceVersion;
use reconcile_store::events::{WatchEvent, WatchStream};
use reconcile_store::store::Store;
use reconcile_store::views::ResourceView;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use super::response::Body;
use super::{Api, resource};
use crate::api::ResourceService as _;
use crate::errors::ApiError;
use crate::specs::{SpecJson, StatusJson};
use crate::wire::{ResourceJson, WatchEventJson};

const CONTENT_TYPE_NDJSON: &str = "application/x-ndjson";
const CHANNEL_CAPACITY: usize = 8;

/// Serializes watch events into NDJSON lines.
pub(super) struct WatchSerializer {
    definition: &'static Definition,
    specs: &'static [&'static dyn SpecJson],
    statuses: &'static [&'static dyn StatusJson],
}

impl WatchSerializer {
    pub(super) const fn new(
        definition: &'static Definition,
        specs: &'static [&'static dyn SpecJson],
        statuses: &'static [&'static dyn StatusJson],
    ) -> Self {
        Self {
            definition,
            specs,
            statuses,
        }
    }

    pub(super) fn line(&self, event: &WatchEvent) -> Result<Vec<u8>, ApiError> {
        let mut line =
            serde_json::to_vec(&self.event(event)?).map_err(|_error| ApiError::Internal)?;
        line.push(b'\n');

        Ok(line)
    }

    fn event(&self, event: &WatchEvent) -> Result<WatchEventJson, ApiError> {
        Ok(match *event {
            WatchEvent::Added(ref view) => WatchEventJson::Added {
                resource: Box::new(self.view(view)?),
            },
            WatchEvent::Modified { ref old, ref new } => WatchEventJson::Modified {
                old: Box::new(self.view(old)?),
                new: Box::new(self.view(new)?),
            },
            WatchEvent::Deleted(ref view) => WatchEventJson::Deleted {
                resource: Box::new(self.view(view)?),
            },
            WatchEvent::Bookmark(version) => WatchEventJson::Bookmark {
                version: version.get(),
            },
            WatchEvent::Resync => WatchEventJson::Resync,
        })
    }

    fn view(&self, view: &ResourceView) -> Result<ResourceJson, ApiError> {
        resource::view(self.definition, self.specs, self.statuses, view)
    }
}

// Opens the NDJSON stream of events after `from`.
//
// Dropping the response body stops the stream only at the next event of that
// kind, because the pump is parked in `WatchStream::recv` until then.
pub(super) fn open<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &'static Definition,
    from: ResourceVersion,
) -> Response<Body> {
    let stream = api.service.watch(definition.kind, from);
    let serializer = WatchSerializer::new(definition, api.specs, api.statuses);
    let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    let pump = tokio::task::spawn_blocking(move || run(&stream, &serializer, &sender));
    drop(pump);

    let body = StreamBody::new(ReceiverStream::new(receiver)).boxed();
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::OK;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_NDJSON));

    response
}

// Reads the store stream off the executor and forwards serialized lines.
fn run(
    stream: &WatchStream,
    serializer: &WatchSerializer,
    sender: &mpsc::Sender<Result<Frame<Bytes>, Infallible>>,
) {
    while let Some(event) = stream.recv() {
        let Ok(line) = serializer.line(&event) else {
            break;
        };
        if sender
            .blocking_send(Ok(Frame::data(Bytes::from(line))))
            .is_err()
        {
            break;
        }
    }
}
