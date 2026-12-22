//! TPM persistence commands.

use super::TpmCommand;
use crate::auth::Area;
use crate::buffer::Encoder;
use crate::error::Result;
use crate::handles::{HierarchyHandle, PersistentHandle, TransientHandle};
use crate::response::Body;
use crate::tags::TPM2_ST_SESSIONS;

const TPM2_CC_EVICT_CONTROL: u32 = 0x0000_0120;

pub(crate) struct EvictControlCommand {
    pub(crate) auth: HierarchyHandle,
    pub(crate) object: TransientHandle,
    pub(crate) persistent: PersistentHandle,
}

impl TpmCommand for EvictControlCommand {
    type Output<'a> = ();

    const TAG: u16 = TPM2_ST_SESSIONS;
    const COMMAND_CODE: u32 = TPM2_CC_EVICT_CONTROL;

    fn encode(&self, encoder: &mut Encoder) -> Result<()> {
        encoder.write_handle(self.auth)?;
        encoder.write_handle(self.object)?;
        Area::Password.encode_sized(encoder)?;
        encoder.write_handle(self.persistent)?;
        Ok(())
    }

    fn decode<'a>(&self, _body: &mut Body<'a>) -> Result<Self::Output<'a>> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn response_bytes(tag: u16, body: &[u8]) -> Vec<u8> {
        let size = 10_usize
            .checked_add(body.len())
            .expect("response size should fit usize");
        let mut response = Vec::with_capacity(size);
        response.extend_from_slice(&tag.to_be_bytes());
        response.extend_from_slice(&u32::try_from(size).unwrap_or(0).to_be_bytes());
        response.extend_from_slice(&0_u32.to_be_bytes());
        response.extend_from_slice(body);
        response
    }

    #[test]
    fn evict_control_command_encodes_and_decodes() {
        // ARRANGE
        let command = EvictControlCommand {
            auth: HierarchyHandle::OWNER,
            object: TransientHandle::from(0x8000_0001),
            persistent: PersistentHandle::new(0x8100_0001),
        };
        let mut buffer = Encoder::new(EvictControlCommand::TAG, EvictControlCommand::COMMAND_CODE);
        let response = response_bytes(TPM2_ST_SESSIONS, &[]);
        let mut body = Body::from_response(&response).expect("response should parse");

        // ACT
        let encode_result = command.encode(&mut buffer);
        let finalized = buffer.finalize();
        let decode_result = command.decode(&mut body);

        // ASSERT
        assert!(encode_result.is_ok(), "evict control should encode");
        assert!(finalized.is_ok(), "evict control should finalize");
        let finalized = finalized.unwrap_or_default();
        assert_eq!(
            finalized.get(10..18),
            Some(&[0x40, 0x00, 0x00, 0x01, 0x80, 0x00, 0x00, 0x01][..]),
            "evict control should encode auth and transient handles"
        );
        assert_eq!(
            finalized.get(finalized.len().saturating_sub(4)..),
            Some(0x8100_0001_u32.to_be_bytes().as_slice()),
            "evict control should encode the persistent handle"
        );
        assert!(decode_result.is_ok(), "evict control decode should succeed");
    }
}
