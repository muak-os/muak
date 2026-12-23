//! TPM capability query commands.

use super::TpmCommand;
use crate::buffer::Encoder;
use crate::error::Result;
use crate::handles::PersistentHandle;
use crate::response::Body;
use crate::tags::TPM2_ST_NO_SESSIONS;

const TPM2_CC_GET_CAPABILITY: u32 = 0x0000_017A;
const TPM_CAP_HANDLES: u32 = 0x0000_0001;

pub(crate) struct HandleExistsCommand {
    pub(crate) handle: PersistentHandle,
}

impl TpmCommand for HandleExistsCommand {
    type Output<'a> = bool;

    const TAG: u16 = TPM2_ST_NO_SESSIONS;
    const COMMAND_CODE: u32 = TPM2_CC_GET_CAPABILITY;

    fn encode(&self, encoder: &mut Encoder) -> Result<()> {
        encoder.write_u32(TPM_CAP_HANDLES)?;
        encoder.write_handle(self.handle)?;
        encoder.write_u32(1)
    }

    fn decode<'a>(&self, body: &mut Body<'a>) -> Result<Self::Output<'a>> {
        let _more_data = body.read_u8()?;
        let _capability = body.read_u32()?;
        let _data_capability = body.read_u32()?;
        let count = body.read_u32()?;
        let mut found = false;
        for _ in 0..count {
            let handle = body.read_u32()?;
            found |= handle == self.handle.raw();
        }

        Ok(found)
    }
}

#[cfg(test)]
pub(crate) fn response_body(handles: &[u32]) -> alloc::vec::Vec<u8> {
    let mut body = alloc::vec::Vec::new();
    body.push(0);
    body.extend_from_slice(&TPM_CAP_HANDLES.to_be_bytes());
    body.extend_from_slice(&TPM_CAP_HANDLES.to_be_bytes());
    body.extend_from_slice(&u32::try_from(handles.len()).unwrap_or(0).to_be_bytes());
    for handle in handles {
        body.extend_from_slice(&handle.to_be_bytes());
    }
    body
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::tags::TPM2_ST_NO_SESSIONS;

    fn response_bytes(body: &[u8]) -> Vec<u8> {
        let size = 10_usize
            .checked_add(body.len())
            .expect("response size should fit usize");
        let mut response = Vec::with_capacity(size);
        response.extend_from_slice(&TPM2_ST_NO_SESSIONS.to_be_bytes());
        response.extend_from_slice(&u32::try_from(size).unwrap_or(0).to_be_bytes());
        response.extend_from_slice(&0_u32.to_be_bytes());
        response.extend_from_slice(body);
        response
    }

    #[test]
    fn handle_exists_command_encodes_get_capability_query() {
        // ARRANGE
        let command = HandleExistsCommand {
            handle: PersistentHandle::new(0x8100_0001),
        };
        let mut buffer = Encoder::new(HandleExistsCommand::TAG, HandleExistsCommand::COMMAND_CODE);

        // ACT
        let encode_result = command.encode(&mut buffer);
        let finalized = buffer.finalize();

        // ASSERT
        assert!(encode_result.is_ok(), "handle exists should encode");
        let finalized = finalized.expect("handle exists should finalize");
        assert_eq!(
            finalized.get(6..10),
            Some(TPM2_CC_GET_CAPABILITY.to_be_bytes().as_slice()),
            "command code should be get capability"
        );
        assert_eq!(
            finalized.get(10..22),
            Some(&[0, 0, 0, 1, 0x81, 0x00, 0x00, 0x01, 0, 0, 0, 1][..]),
            "payload should query one persistent handle"
        );
    }

    #[test]
    fn handle_exists_command_decodes_presence() {
        // ARRANGE
        let command = HandleExistsCommand {
            handle: PersistentHandle::new(0x8100_0001),
        };
        let present_response = response_bytes(&response_body(&[0x8100_0001]));
        let absent_response = response_bytes(&response_body(&[]));
        let mut present_body =
            Body::from_response(&present_response).expect("response should parse");
        let mut absent_body = Body::from_response(&absent_response).expect("response should parse");

        // ACT
        let present = command.decode(&mut present_body);
        let absent = command.decode(&mut absent_body);

        // ASSERT
        assert_eq!(present.ok(), Some(true), "present handle should match");
        assert_eq!(absent.ok(), Some(false), "absent handle should not match");
    }

    #[test]
    fn handle_exists_command_returns_false_for_other_handles() {
        // ARRANGE
        let command = HandleExistsCommand {
            handle: PersistentHandle::new(0x8100_0001),
        };
        let response = response_bytes(&response_body(&[0x8100_0002, 0x8100_0003]));
        let mut body = Body::from_response(&response).expect("response should parse");

        // ACT
        let result = command.decode(&mut body);

        // ASSERT
        assert_eq!(result.ok(), Some(false), "other handles should not match");
    }

    #[test]
    fn handle_exists_command_rejects_truncated_handle_array() {
        // ARRANGE
        let command = HandleExistsCommand {
            handle: PersistentHandle::new(0x8100_0001),
        };
        let full = response_body(&[0x8100_0001, 0x8100_0002]);
        let response = response_bytes(&full[..full.len() - 4]);
        let mut body = Body::from_response(&response).expect("response should parse");

        // ACT
        let result = command.decode(&mut body);

        // ASSERT
        assert!(result.is_err(), "truncated handle array should fail");
    }

    #[test]
    fn handle_exists_command_rejects_short_response() {
        // ARRANGE
        let command = HandleExistsCommand {
            handle: PersistentHandle::new(0x8100_0001),
        };
        let response = response_bytes(&[0]);
        let mut body = Body::from_response(&response).expect("response should parse");

        // ACT
        let result = command.decode(&mut body);

        // ASSERT
        assert!(result.is_err(), "short capability response should fail");
    }
}
