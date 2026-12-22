//! TPM2 authorization helpers.

use crate::buffer::Encoder;
use crate::error::Result;
use crate::handles::SessionHandle;

const TPM2_RS_PW: u32 = 0x4000_0009;
const EMPTY_NONCE_SIZE: u16 = 0;
const EMPTY_HMAC_SIZE: u16 = 0;
const PASSWORD_SESSION_ATTRIBUTES: u8 = 1;
const POLICY_SESSION_ATTRIBUTES: u8 = 0;
const SINGLE_AREA_SIZE: u32 = 9;

pub(crate) enum Area {
    Password,
    Policy(SessionHandle),
}

impl Area {
    pub(crate) fn encode_sized(&self, encoder: &mut Encoder) -> Result<()> {
        encoder.write_u32(SINGLE_AREA_SIZE)?;
        match *self {
            Self::Password => {
                encoder.write_u32(TPM2_RS_PW)?;
                encoder.write_u16(EMPTY_NONCE_SIZE)?;
                encoder.write_u8(PASSWORD_SESSION_ATTRIBUTES)?;
                encoder.write_u16(EMPTY_HMAC_SIZE)?;
            }
            Self::Policy(session) => {
                encoder.write_handle(session)?;
                encoder.write_u16(EMPTY_NONCE_SIZE)?;
                encoder.write_u8(POLICY_SESSION_ATTRIBUTES)?;
                encoder.write_u16(EMPTY_HMAC_SIZE)?;
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_area_matches_expected_wire_format() {
        // ARRANGE
        let mut buffer = Encoder::new(0, 0);

        // ACT
        let encoded = Area::Password.encode_sized(&mut buffer);
        let finalized = buffer.finalize();

        // ASSERT
        assert!(encoded.is_ok(), "password auth area should encode");
        assert!(finalized.is_ok(), "password auth area should finalize");
        let finalized = finalized.ok().unwrap_or_default();
        assert_eq!(
            finalized.get(10..23),
            Some(&[0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 1, 0, 0][..]),
            "password auth should match wire format"
        );
    }

    #[test]
    fn policy_area_matches_expected_wire_format() {
        // ARRANGE
        let mut buffer = Encoder::new(0, 0);

        // ACT
        let encoded = Area::Policy(SessionHandle::from(0x0300_0000)).encode_sized(&mut buffer);
        let finalized = buffer.finalize();

        // ASSERT
        assert!(encoded.is_ok(), "policy auth area should encode");
        assert!(finalized.is_ok(), "policy auth area should finalize");
        let finalized = finalized.ok().unwrap_or_default();
        assert_eq!(
            finalized.get(10..23),
            Some(&[0, 0, 0, 9, 0x03, 0, 0, 0, 0, 0, 0, 0, 0][..]),
            "policy auth should match wire format"
        );
    }
}
