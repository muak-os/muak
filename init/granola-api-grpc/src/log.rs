use granola_api::log::{Level, Stream};
use granola_api_io::{Entry, Source};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use crate::proto::log::log_service_server::{LogService, LogServiceServer};
use crate::proto::log::{
    FollowLogsRequest, GetLogsRequest, GetLogsResponse, Level as ProtoLevel,
    LogEntry as ProtoLogEntry, Stream as ProtoStream,
};

pub(crate) struct Adapter<R> {
    reader: R,
}

#[tonic::async_trait]
impl<R> LogService for Adapter<R>
where
    R: Source + Send + Sync + 'static,
{
    async fn get_logs(
        &self,
        request: Request<GetLogsRequest>,
    ) -> Result<Response<GetLogsResponse>, Status> {
        let req = request.into_inner();

        let service = if req.service.is_empty() {
            None
        } else {
            Some(req.service)
        };

        let entries = self
            .reader
            .query(service, usize::try_from(req.tail).unwrap_or_default())
            .await;

        let proto_entries: Vec<ProtoLogEntry> = entries.into_iter().map(to_proto_entry).collect();

        Ok(Response::new(GetLogsResponse {
            entries: proto_entries,
        }))
    }

    type FollowLogsStream = ReceiverStream<Result<ProtoLogEntry, Status>>;

    async fn follow_logs(
        &self,
        request: Request<FollowLogsRequest>,
    ) -> Result<Response<Self::FollowLogsStream>, Status> {
        let req = request.into_inner();
        let service_filter = if req.service.is_empty() {
            None
        } else {
            Some(req.service)
        };

        let mut broadcast_rx = self
            .reader
            .subscribe()
            .await
            .ok_or_else(|| Status::internal("Failed to subscribe to log stream"))?;

        let (tx, rx) = mpsc::channel(128);
        tokio::spawn(async move {
            loop {
                match broadcast_rx.recv().await {
                    Ok(entry) => {
                        // Apply service filter if set.
                        if let Some(ref filter) = service_filter
                            && entry.service != *filter
                        {
                            continue;
                        }
                        if tx.send(Ok(to_proto_entry(entry))).await.is_err() {
                            break; // Client disconnected.
                        }
                    }
                    Err(RecvError::Lagged(count)) => {
                        kmsg::warn!("Log follower lagged, skipped {count} entries");
                    }
                    Err(RecvError::Closed) => {
                        break;
                    }
                }
            }
        });

        Ok(Response::new(ReceiverStream::new(rx)))
    }
}

pub(crate) fn service<R>(reader: R) -> LogServiceServer<Adapter<R>>
where
    R: Source + Send + Sync + 'static,
{
    LogServiceServer::new(Adapter { reader })
}

fn to_proto_entry(entry: Entry) -> ProtoLogEntry {
    ProtoLogEntry {
        timestamp: entry.timestamp_nanos,
        service: entry.service,
        stream: match entry.stream {
            Stream::Stdout => ProtoStream::Stdout.into(),
            Stream::Stderr => ProtoStream::Stderr.into(),
        },
        level: match entry.level {
            Level::Error => ProtoLevel::Error.into(),
            Level::Warn => ProtoLevel::Warn.into(),
            Level::Info => ProtoLevel::Info.into(),
            Level::Debug => ProtoLevel::Debug.into(),
        },
        message: entry.message,
    }
}

#[cfg(test)]
mod tests {
    use core::future::{Future, ready};
    use core::time::Duration;

    use tokio::sync::broadcast;
    use tokio_stream::StreamExt as _;
    use tonic::Request;

    use super::*;

    struct FakeSource {
        entries: Vec<Entry>,
        live: Option<broadcast::Sender<Entry>>,
    }

    impl Source for FakeSource {
        fn query(
            &self,
            service: Option<String>,
            tail: usize,
        ) -> impl Future<Output = Vec<Entry>> + Send {
            ready(query_entries(self, service.as_deref(), tail))
        }

        fn subscribe(&self) -> impl Future<Output = Option<broadcast::Receiver<Entry>>> + Send {
            ready(self.live.as_ref().map(broadcast::Sender::subscribe))
        }
    }

    fn make_entry(service: &str, stream: Stream, message: &str, ts: u64) -> Entry {
        Entry {
            timestamp_nanos: ts,
            service: service.to_owned(),
            stream,
            level: Level::Info,
            message: message.to_owned(),
        }
    }

    fn query_entries(source: &FakeSource, service: Option<&str>, tail: usize) -> Vec<Entry> {
        let matching: Vec<Entry> = source
            .entries
            .iter()
            .filter(|entry| match service {
                Some(name) if !name.is_empty() => entry.service == name,
                _ => true,
            })
            .cloned()
            .collect();

        if tail == 0 {
            return matching;
        }

        let skip = matching.len().saturating_sub(tail);
        matching.into_iter().skip(skip).collect()
    }

    fn fake_source(entries: Vec<Entry>) -> FakeSource {
        FakeSource {
            entries,
            live: None,
        }
    }

    fn live_source(entries: Vec<Entry>) -> (FakeSource, broadcast::Sender<Entry>) {
        let (live, _) = broadcast::channel(16);
        (
            FakeSource {
                entries,
                live: Some(live.clone()),
            },
            live,
        )
    }

    #[test]
    fn to_proto_entry_stdout() {
        // ARRANGE
        let entry = make_entry("svc", Stream::Stdout, "hello", 12345);

        // ACT
        let proto = to_proto_entry(entry);

        // ASSERT
        assert_eq!(proto.timestamp, 12345);
        assert_eq!(proto.service, "svc");
        assert_eq!(proto.message, "hello");
        assert_eq!(proto.stream, i32::from(ProtoStream::Stdout));
        assert_eq!(proto.level, i32::from(ProtoLevel::Info));
    }

    #[test]
    fn to_proto_entry_stderr() {
        // ARRANGE
        let entry = make_entry("svc", Stream::Stderr, "err-line", 99);

        // ACT
        let proto = to_proto_entry(entry);

        // ASSERT
        assert_eq!(proto.stream, i32::from(ProtoStream::Stderr));
    }

    #[test]
    fn to_proto_entry_maps_all_levels() {
        // ARRANGE
        let levels = [
            (Level::Error, ProtoLevel::Error),
            (Level::Warn, ProtoLevel::Warn),
            (Level::Info, ProtoLevel::Info),
            (Level::Debug, ProtoLevel::Debug),
        ];

        for (internal, expected_proto) in levels {
            // ACT
            let entry = Entry {
                timestamp_nanos: 0,
                service: "svc".to_owned(),
                stream: Stream::Stdout,
                level: internal,
                message: String::new(),
            };
            let proto = to_proto_entry(entry);

            // ASSERT
            assert_eq!(proto.level, i32::from(expected_proto));
        }
    }

    #[tokio::test]
    async fn get_logs_all_services_no_filter() {
        // ARRANGE
        let source = fake_source(vec![
            make_entry("svc-a", Stream::Stdout, "msg-a", 1),
            make_entry("svc-b", Stream::Stdout, "msg-b", 2),
        ]);
        let adapter = Adapter { reader: source };
        let request = Request::new(GetLogsRequest {
            service: String::new(),
            tail: 0,
        });

        // ACT
        let response = adapter.get_logs(request).await.expect("get_logs failed");

        // ASSERT
        let entries = response.into_inner().entries;
        assert_eq!(entries.len(), 2);
    }

    #[tokio::test]
    async fn get_logs_filtered_by_service() {
        // ARRANGE
        let source = fake_source(vec![
            make_entry("svc-a", Stream::Stdout, "from-a", 1),
            make_entry("svc-b", Stream::Stdout, "from-b", 2),
        ]);
        let adapter = Adapter { reader: source };
        let request = Request::new(GetLogsRequest {
            service: "svc-a".to_owned(),
            tail: 0,
        });

        // ACT
        let response = adapter.get_logs(request).await.expect("get_logs failed");

        // ASSERT
        let entries = response.into_inner().entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries.first().map(|entry| entry.service.as_str()),
            Some("svc-a")
        );
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("from-a")
        );
    }

    #[tokio::test]
    async fn get_logs_with_tail_limit() {
        // ARRANGE
        let entries = (0..5_u64)
            .map(|number| make_entry("svc", Stream::Stdout, &format!("msg{number}"), number))
            .collect();
        let source = fake_source(entries);
        let adapter = Adapter { reader: source };
        let request = Request::new(GetLogsRequest {
            service: "svc".to_owned(),
            tail: 2,
        });

        // ACT
        let response = adapter.get_logs(request).await.expect("get_logs failed");

        // ASSERT
        let entries = response.into_inner().entries;
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("msg3")
        );
        assert_eq!(
            entries.get(1).map(|entry| entry.message.as_str()),
            Some("msg4")
        );
    }

    #[tokio::test]
    async fn follow_logs_receives_live_entries_no_filter() {
        // ARRANGE
        let (source, live) = live_source(Vec::new());
        let adapter = Adapter { reader: source };
        let request = Request::new(FollowLogsRequest {
            service: String::new(),
        });

        // ACT
        let response = adapter
            .follow_logs(request)
            .await
            .expect("follow_logs failed");
        let mut stream = response.into_inner();
        drop(live.send(make_entry("svc", Stream::Stdout, "live-entry", 1)));

        // ASSERT
        let item = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .expect("timed out")
            .expect("stream ended")
            .expect("stream error");
        assert_eq!(item.message, "live-entry");
    }

    #[tokio::test]
    async fn follow_logs_filters_by_service() {
        // ARRANGE
        let (source, live) = live_source(Vec::new());
        let adapter = Adapter { reader: source };
        let request = Request::new(FollowLogsRequest {
            service: "wanted".to_owned(),
        });

        // ACT
        let response = adapter
            .follow_logs(request)
            .await
            .expect("follow_logs failed");
        let mut stream = response.into_inner();
        drop(live.send(make_entry("other", Stream::Stdout, "ignored", 1)));
        drop(live.send(make_entry("wanted", Stream::Stdout, "expected", 2)));

        // ASSERT
        let item = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .expect("timed out")
            .expect("stream ended")
            .expect("stream error");
        assert_eq!(item.message, "expected");
        assert_eq!(item.service, "wanted");
    }

    #[tokio::test]
    async fn follow_logs_missing_subscription_returns_error() {
        // ARRANGE
        let adapter = Adapter {
            reader: fake_source(Vec::new()),
        };
        let request = Request::new(FollowLogsRequest {
            service: String::new(),
        });

        // ACT
        let result = adapter.follow_logs(request).await;

        // ASSERT
        let status = result.expect_err("missing subscription should fail");
        assert_eq!(status.code(), tonic::Code::Internal);
    }

    #[tokio::test]
    async fn follow_logs_closed_source_terminates_stream() {
        // ARRANGE
        let (source, live) = live_source(Vec::new());
        let adapter = Adapter { reader: source };
        let request = Request::new(FollowLogsRequest {
            service: String::new(),
        });
        let response = adapter
            .follow_logs(request)
            .await
            .expect("follow_logs failed");
        let mut stream = response.into_inner();

        // ACT
        drop(adapter);
        drop(live);

        // ASSERT
        let next = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .expect("timed out");
        assert!(next.is_none(), "stream should end when the source closes");
    }
}
