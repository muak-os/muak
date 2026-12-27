//! Integration tests for concrete body polling and file chunking.

#[cfg(test)]
mod tests {

    use std::path::PathBuf;

    use api::error::{ApiError, Code};
    use api_http::body::{Body, File, Lines};
    use api_http::{MAX_ERROR_BODY, MAX_JSON_BODY, MAX_UPLOAD_BODY};
    use http_body::Body as HttpBody;
    use http_body_util::BodyExt as _;
    use hyper::body::Bytes;
    use tempfile::TempDir;
    use tokio::sync::mpsc;

    const CHUNK: usize = 64 * 1024;

    fn temp_file(data: &[u8]) -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let path = dir.path().join("payload.bin");
        std::fs::write(&path, data).expect("payload should be written");

        (dir, path)
    }

    async fn collect_chunks<B>(mut body: B) -> Vec<Vec<u8>>
    where
        B: HttpBody<Data = Bytes, Error = ApiError> + Unpin,
    {
        let mut chunks = Vec::new();
        while let Some(frame) = body.frame().await {
            let frame = frame.expect("body frame should succeed");
            chunks.extend(frame.into_data().ok().map(|data| data.to_vec()));
        }

        chunks
    }

    #[tokio::test]
    async fn full_body_yields_single_chunk_and_ends() {
        // ARRANGE
        let mut body = Body::Full(Bytes::from_static(b"payload"));
        let ended_before = body.is_end_stream();
        let size_before = body.size_hint().exact();

        // ACT
        let first = body.frame().await;
        let second = body.frame().await;

        // ASSERT
        assert!(!ended_before);
        assert_eq!(size_before, Some(7));
        assert_eq!(
            first.unwrap().unwrap().into_data().unwrap(),
            Bytes::from_static(b"payload")
        );
        assert!(second.is_none());
        assert!(body.is_end_stream());
        assert_eq!(body.size_hint().exact(), Some(0));
    }

    #[tokio::test]
    async fn lines_body_streams_chunks_until_channel_closes() {
        // ARRANGE
        let (tx, rx) = mpsc::channel(4);
        let body = Lines::new(rx);
        tx.send(Bytes::from_static(b"first\n")).await.unwrap();
        tx.send(Bytes::from_static(b"second\n")).await.unwrap();

        // ACT
        drop(tx);
        let chunks = collect_chunks(body).await;

        // ASSERT
        assert_eq!(chunks, vec![b"first\n".to_vec(), b"second\n".to_vec()]);
    }

    #[tokio::test]
    async fn empty_lines_body_ends_when_channel_closes() {
        // ARRANGE
        let (tx, rx) = mpsc::channel(1);
        let body = Body::Lines(Lines::new(rx));

        // ACT
        drop(tx);
        let chunks = collect_chunks(body).await;

        // ASSERT
        assert_eq!(chunks, Vec::<Vec<u8>>::new());
    }

    #[tokio::test]
    async fn file_body_streams_bounded_chunks_until_eof() {
        // ARRANGE
        let length = CHUNK + 100;
        let data = vec![b'p'; length];
        let (_dir, path) = temp_file(&data);
        let file = File::open(&path).expect("file should open");

        // ACT
        let size_hint = file.size_hint().exact();
        let chunks = collect_chunks(Body::File(file)).await;

        // ASSERT
        assert_eq!(size_hint, None);
        assert!(chunks.len() >= 2);
        assert!(chunks.iter().all(|chunk| chunk.len() <= CHUNK));
        let joined: Vec<u8> = chunks.into_iter().flatten().collect();
        assert_eq!(joined, data);
    }

    #[tokio::test]
    async fn file_body_uses_read_eof_across_growth_and_shrink() {
        // ARRANGE
        let (_dir, path) = temp_file(b"seed");
        let grown = File::open(&path).expect("file should open");
        std::fs::write(&path, b"grown beyond the original metadata").expect("file should grow");
        let (_shrink_dir, shrink_path) = temp_file(b"longer initial payload");
        let shrunk = File::open(&shrink_path).expect("file should open");
        std::fs::write(&shrink_path, b"tiny").expect("file should shrink");

        // ACT
        let grown_chunks = collect_chunks(Body::File(grown)).await;
        let shrunk_chunks = collect_chunks(Body::File(shrunk)).await;

        // ASSERT
        let grown_data: Vec<u8> = grown_chunks.into_iter().flatten().collect();
        let shrunk_data: Vec<u8> = shrunk_chunks.into_iter().flatten().collect();
        assert_eq!(grown_data, b"grown beyond the original metadata");
        assert_eq!(shrunk_data, b"tiny");
    }

    #[tokio::test]
    async fn empty_file_body_ends_without_chunks() {
        // ARRANGE
        let (_dir, path) = temp_file(b"");
        let file = File::open(&path).expect("file should open");

        // ACT
        let size_hint = file.size_hint().exact();
        let chunks = collect_chunks(file).await;

        // ASSERT
        assert_eq!(size_hint, None);
        assert_eq!(chunks, Vec::<Vec<u8>>::new());
    }

    #[test]
    fn missing_file_open_returns_error() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let path = dir.path().join("missing.bin");

        // ACT
        let error = File::open(&path).err().expect("missing file should fail");

        // ASSERT
        assert_eq!(error.code(), Code::Internal);
    }

    #[test]
    fn upload_and_error_limits_are_exact() {
        // ARRANGE
        let expected_upload = 16_u64 * 1024 * 1024 * 1024;

        // ACT
        let upload = MAX_UPLOAD_BODY;
        let json = MAX_JSON_BODY;
        let error = MAX_ERROR_BODY;

        // ASSERT
        assert_eq!(upload, expected_upload);
        assert_eq!(json, 4 * 1024 * 1024);
        assert_eq!(error, 64 * 1024);
    }
}
