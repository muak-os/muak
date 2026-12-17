//! Pure line extraction helpers for the streaming client.

pub(super) fn extract(buffer: &mut Vec<u8>) -> std::io::Result<Option<String>> {
    let Some(position) = buffer.iter().position(|byte| *byte == b'\n') else {
        return Ok(None);
    };
    let mut line = buffer.drain(..=position).collect::<Vec<_>>();
    line.pop();
    strip_carriage_return(&mut line);

    decode(line).map(Some)
}

pub(super) fn extract_tail(buffer: &mut Vec<u8>) -> std::io::Result<Option<String>> {
    if buffer.is_empty() {
        return Ok(None);
    }
    let mut line = core::mem::take(buffer);
    strip_carriage_return(&mut line);

    decode(line).map(Some)
}

fn strip_carriage_return(line: &mut Vec<u8>) {
    if line.last() == Some(&b'\r') {
        line.pop();
    }
}

fn decode(line: Vec<u8>) -> std::io::Result<String> {
    String::from_utf8(line)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::{extract, extract_tail};

    #[test]
    fn extract_strips_lf_and_crlf() {
        // ARRANGE
        let mut buffer = b"first\r\nsecond\n".to_vec();

        // ACT
        let first = extract(&mut buffer).unwrap();
        let second = extract(&mut buffer).unwrap();
        let third = extract(&mut buffer).unwrap();

        // ASSERT
        assert_eq!(first.as_deref(), Some("first"));
        assert_eq!(second.as_deref(), Some("second"));
        assert_eq!(third, None);
        assert_eq!(buffer.len(), 0);
    }

    #[test]
    fn extract_handles_split_multibyte_utf8_across_buffer_additions() {
        // ARRANGE
        let mut buffer = b"muak".to_vec();
        buffer.push(0xC3);

        // ACT
        let first = extract(&mut buffer).unwrap();
        buffer.extend_from_slice(&[0xA9, b'\n']);
        let second = extract(&mut buffer).unwrap();

        // ASSERT
        assert_eq!(first, None);
        assert_eq!(second.as_deref(), Some("muaké"));
        assert_eq!(buffer.len(), 0);
    }

    #[test]
    fn extract_rejects_invalid_utf8() {
        // ARRANGE
        let mut buffer = vec![b'a', 0xFF, b'\n'];

        // ACT
        let error = extract(&mut buffer).unwrap_err();

        // ASSERT
        assert_eq!(error.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn extract_leaves_unterminated_leftover_for_eof_tail() {
        // ARRANGE
        let mut buffer = b"partial\r".to_vec();

        // ACT
        let line = extract(&mut buffer).unwrap();
        let tail = extract_tail(&mut buffer).unwrap();
        let end = extract_tail(&mut buffer).unwrap();

        // ASSERT
        assert_eq!(line, None);
        assert_eq!(tail.as_deref(), Some("partial"));
        assert_eq!(end, None);
    }
}
