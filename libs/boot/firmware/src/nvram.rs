//! UEFI firmware variable value decoding.

use secureboot::variable::{Id, Store};

/// Reads a firmware variable from `store` and decodes it as a UTF-16 string.
///
/// # Errors
///
/// Returns an error if the store cannot read the firmware variable.
pub fn read_string<S: Store>(store: &S, id: &Id) -> Result<Option<String>, S::Error> {
    let mut bytes = Vec::new();
    let present = store.read(id, &mut |chunk| {
        bytes.extend_from_slice(chunk);
        true
    })?;

    Ok(present.then(|| decode_string(&bytes)))
}

fn decode_string(bytes: &[u8]) -> String {
    let mut units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect();

    while units.last() == Some(&0) {
        units.pop();
    }

    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_string_trims_trailing_nul() {
        // ARRANGE
        let mut bytes: Vec<u8> = "Muak".encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.extend_from_slice(&[0, 0]);

        // ACT
        let decoded = decode_string(&bytes);

        // ASSERT
        assert_eq!(decoded, "Muak");
    }

    #[test]
    fn decode_string_ignores_trailing_partial_unit() {
        // ARRANGE
        let mut bytes: Vec<u8> = "Hi".encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.push(0);

        // ACT
        let decoded = decode_string(&bytes);

        // ASSERT
        assert_eq!(decoded, "Hi");
    }

    #[test]
    fn decode_string_of_empty_bytes_is_empty() {
        // ARRANGE
        let bytes: [u8; 0] = [];

        // ACT
        let decoded = decode_string(&bytes);

        // ASSERT
        assert!(decoded.is_empty(), "empty bytes decode to an empty string");
    }
}
