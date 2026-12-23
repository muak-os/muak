//! High-level TPM2 seal/unseal operations.

use crate::blob::Sealed;
use crate::commands::{
    self, CreateCommand, CreatePrimaryCommand, EvictControlCommand, FlushContextCommand,
    HandleExistsCommand, LoadCommand, PolicyPcrCommand, StartAuthCommand, UnsealCommand,
};
use crate::error::{Result, Tpm2Error};
use crate::handles::{HierarchyHandle, PersistentHandle, SessionHandle, TransientHandle};
use crate::pcr::{Digest, compute_policy_digest};
use crate::transport::Transport;

const SRK_HANDLE: PersistentHandle = PersistentHandle::new(0x8100_0001);
const TPM_RC_NV_DEFINED: u32 = 0x0000_014C;

/// Result returned from a seal operation.
pub struct SealResult {
    /// The sealed TPM2 blob.
    pub blob: Sealed,
    /// The policy digest used for sealing.
    pub policy_digest: Digest,
}

/// A TPM2 transport whose Storage Root Key has been verified present.
pub struct Prepared<'a> {
    transport: &'a mut dyn Transport,
}

/// Verifies the Storage Root Key exists, creating it once when missing.
///
/// # Errors
///
/// Returns an error if the existence query or the SRK creation commands fail.
pub fn prepare<T: Transport>(transport: &mut T) -> Result<Prepared<'_>> {
    let exists = commands::execute(transport, &HandleExistsCommand { handle: SRK_HANDLE })?;
    if !exists {
        create_srk(transport)?;
    }

    Ok(Prepared { transport })
}

/// Seals data to PCR#11 with the given expected PCR value.
///
/// # Errors
///
/// Returns an error if the transport exchange or command execution fails. The
/// encoded command is capped at `MAX_COMMAND_SIZE`, and both sealed parts must
/// fit the caps enforced by `Sealed::try_new`, where the private-part cap is the
/// binding limit in practice; either limit fails with `Tpm2Error::BufferTooLarge`.
/// Both caps comfortably cover the crate's intended secret sizes, so larger
/// plaintext fails loudly rather than corrupting anything.
pub fn seal(prepared: &mut Prepared<'_>, data: &[u8], expected_pcr: &Digest) -> Result<SealResult> {
    let transport = &mut *prepared.transport;
    let policy_digest = compute_policy_digest(expected_pcr);
    let (pub_data, priv_data) = commands::execute(
        transport,
        &CreateCommand {
            parent_handle: SRK_HANDLE,
            policy_digest: &policy_digest,
            data,
        },
    )?;

    Ok(SealResult {
        blob: Sealed::try_new(pub_data, priv_data)?,
        policy_digest,
    })
}

/// Unseals data using the given nonce and current PCR#11 values.
///
/// The unsealed bytes are copied into `out` and returned as a prefix of it;
/// the caller owns zeroizing that buffer once it holds key material.
///
/// # Errors
///
/// Returns an error if the transport exchange, object loading, policy setup, or
/// unsealing fails, or if `out` cannot hold the unsealed bytes with
/// `Tpm2Error::OutputTooSmall`.
pub fn unseal<'a>(
    prepared: &mut Prepared<'_>,
    blob: &Sealed,
    nonce: &[u8],
    out: &'a mut [u8],
) -> Result<&'a [u8]> {
    let transport = &mut *prepared.transport;
    let obj_handle = commands::execute(
        transport,
        &LoadCommand {
            parent_handle: SRK_HANDLE,
            pub_data: blob.public(),
            priv_data: blob.private(),
        },
    )?;
    let session = commands::execute(transport, &StartAuthCommand { nonce })?;

    let result = unseal_with_policy(transport, obj_handle, session, out);

    drop(commands::execute(
        transport,
        &FlushContextCommand { handle: session },
    ));
    drop(commands::execute(
        transport,
        &FlushContextCommand { handle: obj_handle },
    ));

    result
}

fn create_srk(transport: &mut dyn Transport) -> Result<()> {
    let transient_handle = commands::execute(transport, &CreatePrimaryCommand)?;

    let persisted = commands::execute(
        transport,
        &EvictControlCommand {
            auth: HierarchyHandle::OWNER,
            object: transient_handle,
            persistent: SRK_HANDLE,
        },
    );
    let result = match persisted {
        Err(Tpm2Error::TpmError(TPM_RC_NV_DEFINED)) => Ok(()),
        persisted => persisted,
    };
    drop(commands::execute(
        transport,
        &FlushContextCommand {
            handle: transient_handle,
        },
    ));
    result
}

fn unseal_with_policy<'a>(
    transport: &mut dyn Transport,
    object_handle: TransientHandle,
    session_handle: SessionHandle,
    out: &'a mut [u8],
) -> Result<&'a [u8]> {
    commands::execute(
        transport,
        &PolicyPcrCommand {
            session_handle,
            pcr_digest: &[],
        },
    )?;
    let data = commands::execute(
        transport,
        &UnsealCommand {
            object_handle,
            session_handle,
        },
    )?;

    copy_out(data, out)
}

fn copy_out<'a>(data: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]> {
    let Some(target) = out.get_mut(..data.len()) else {
        return Err(Tpm2Error::OutputTooSmall {
            needed: data.len(),
            provided: out.len(),
        });
    };
    target.copy_from_slice(data);

    Ok(target)
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;
    use crate::commands::TpmCommand as _;
    use crate::tags::{TPM2_ST_NO_SESSIONS, TPM2_ST_SESSIONS};
    use crate::transport::Transport;

    const TPM_CAP_HANDLES: u32 = 0x0000_0001;
    const TPM2_CC_GET_CAPABILITY: u32 = 0x0000_017A;
    const TPM2_CC_CREATE: u32 = 0x0000_0153;
    const TPM2_CC_CREATE_PRIMARY: u32 = 0x0000_0131;
    const TPM2_CC_EVICT_CONTROL: u32 = 0x0000_0120;
    const TPM2_CC_FLUSH_CONTEXT: u32 = 0x0000_0165;
    const TPM2_CC_LOAD: u32 = 0x0000_0157;
    const TPM2_CC_START_AUTH: u32 = 0x0000_0176;
    const TPM2_CC_POLICY_PCR: u32 = 0x0000_017F;
    const TPM2_CC_UNSEAL: u32 = 0x0000_015E;
    const TPM_RC_ALREADY_DEFINED: u32 = 0x0000_014C;
    const TEST_NONCE: [u8; 32] = [0x55; 32];

    #[derive(Default)]
    struct MockTransport {
        responses: Vec<Vec<u8>>,
        requests: Vec<Vec<u8>>,
        next_response: usize,
    }

    impl MockTransport {
        fn new(responses: Vec<Vec<u8>>) -> Self {
            Self {
                responses,
                requests: Vec::new(),
                next_response: 0,
            }
        }

        fn command_codes(&self) -> Vec<u32> {
            self.requests
                .iter()
                .filter_map(|request| command_code(request))
                .collect()
        }
    }

    impl Transport for MockTransport {
        fn transact(&mut self, request: &[u8]) -> Result<&[u8]> {
            self.requests.push(request.to_vec());
            let response = self
                .responses
                .get(self.next_response)
                .map_or(&[][..], Vec::as_slice);
            self.next_response = self
                .next_response
                .checked_add(1)
                .expect("response index should fit usize");

            Ok(response)
        }
    }

    fn command_code(request: &[u8]) -> Option<u32> {
        let bytes = request.get(6..10)?;
        let mut code = [0_u8; 4];
        code.copy_from_slice(bytes);

        Some(u32::from_be_bytes(code))
    }

    fn body_response(body: &[u8]) -> Vec<u8> {
        response_with_rc(0, body)
    }

    fn error_response(rc: u32) -> Vec<u8> {
        response_with_rc(rc, &[])
    }

    fn response_with_rc(rc: u32, body: &[u8]) -> Vec<u8> {
        let size = 10_usize
            .checked_add(body.len())
            .expect("response size should fit usize");
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&TPM2_ST_NO_SESSIONS.to_be_bytes());
        out.extend_from_slice(&u32::try_from(size).ok().unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&rc.to_be_bytes());
        out.extend_from_slice(body);

        out
    }

    fn sized(data: &[u8]) -> Vec<u8> {
        let capacity = 2_usize
            .checked_add(data.len())
            .expect("sized buffer capacity should fit usize");
        let mut out = Vec::with_capacity(capacity);
        out.extend_from_slice(&u16::try_from(data.len()).ok().unwrap_or(0).to_be_bytes());
        out.extend_from_slice(data);

        out
    }

    fn capability_body(handles: &[u32]) -> Vec<u8> {
        let mut body = Vec::new();
        body.push(0);
        body.extend_from_slice(&TPM_CAP_HANDLES.to_be_bytes());
        body.extend_from_slice(&TPM_CAP_HANDLES.to_be_bytes());
        body.extend_from_slice(&u32::try_from(handles.len()).unwrap_or(0).to_be_bytes());
        for handle in handles {
            body.extend_from_slice(&handle.to_be_bytes());
        }

        body
    }

    fn capability_response(handles: &[u32]) -> Vec<u8> {
        body_response(&capability_body(handles))
    }

    fn present_srk_response() -> Vec<u8> {
        capability_response(&[SRK_HANDLE.raw()])
    }

    fn missing_srk_response() -> Vec<u8> {
        capability_response(&[])
    }

    fn create_primary_response(handle: u32) -> Vec<u8> {
        body_response(&handle.to_be_bytes())
    }

    fn create_response() -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&8_u32.to_be_bytes());
        body.extend_from_slice(&sized(&[1, 2]));
        body.extend_from_slice(&sized(&[3, 4]));

        body_response(&body)
    }

    fn load_response(handle: u32) -> Vec<u8> {
        body_response(&handle.to_be_bytes())
    }

    fn session_response() -> Vec<u8> {
        body_response(&0x0300_0000_u32.to_be_bytes())
    }

    fn unseal_response(data: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        let size = u32::try_from(2_usize.saturating_add(data.len()))
            .ok()
            .unwrap_or(0);
        body.extend_from_slice(&size.to_be_bytes());
        body.extend_from_slice(&sized(data));

        body_response(&body)
    }

    #[test]
    fn prepare_checks_existing_srk_once() {
        // ARRANGE
        let mut transport = MockTransport::new(vec![present_srk_response()]);

        // ACT
        let _prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ASSERT
        assert_eq!(
            transport.command_codes(),
            vec![TPM2_CC_GET_CAPABILITY],
            "preparing with an existing SRK should only query its handle"
        );
    }

    #[test]
    fn prepare_creates_missing_srk_once() {
        // ARRANGE
        let mut transport = MockTransport::new(vec![
            missing_srk_response(),
            create_primary_response(0x8000_0001),
            body_response(&[]),
            body_response(&[]),
        ]);

        // ACT
        let _prepared = prepare(&mut transport).expect("missing SRK should be created");

        // ASSERT
        assert_eq!(
            transport.command_codes(),
            vec![
                TPM2_CC_GET_CAPABILITY,
                TPM2_CC_CREATE_PRIMARY,
                TPM2_CC_EVICT_CONTROL,
                TPM2_CC_FLUSH_CONTEXT,
            ],
            "the missing SRK should be created and persisted once"
        );
    }

    #[test]
    fn prepare_tolerates_already_persisted_srk() {
        // ARRANGE
        let mut transport = MockTransport::new(vec![
            missing_srk_response(),
            create_primary_response(0x8000_0001),
            error_response(TPM_RC_ALREADY_DEFINED),
            body_response(&[]),
        ]);

        // ACT
        let _prepared =
            prepare(&mut transport).expect("an already persisted SRK should not fail prepare");

        // ASSERT
        assert_eq!(
            transport.command_codes(),
            vec![
                TPM2_CC_GET_CAPABILITY,
                TPM2_CC_CREATE_PRIMARY,
                TPM2_CC_EVICT_CONTROL,
                TPM2_CC_FLUSH_CONTEXT,
            ],
            "the transient object should be flushed before accepting the persisted SRK"
        );
    }

    #[test]
    fn prepare_propagates_query_failure_without_creating_srk() {
        // ARRANGE
        let mut transport = MockTransport::new(vec![error_response(0x0000_0101)]);

        // ACT
        let result = prepare(&mut transport);

        // ASSERT
        assert!(
            matches!(result, Err(Tpm2Error::TpmError(0x0000_0101))),
            "query failures should be propagated"
        );
        assert_eq!(
            transport.command_codes(),
            vec![TPM2_CC_GET_CAPABILITY],
            "query failures should not create the SRK"
        );
    }

    #[test]
    fn prepare_propagates_create_failure() {
        // ARRANGE
        let mut transport =
            MockTransport::new(vec![missing_srk_response(), error_response(0x0000_0101)]);

        // ACT
        let result = prepare(&mut transport);

        // ASSERT
        assert!(
            matches!(result, Err(Tpm2Error::TpmError(0x0000_0101))),
            "SRK creation failures should be propagated"
        );
        assert_eq!(
            transport.command_codes(),
            vec![TPM2_CC_GET_CAPABILITY, TPM2_CC_CREATE_PRIMARY],
            "creation failure should stop preparation"
        );
    }

    #[test]
    fn prepare_propagates_evict_failure_after_flushing() {
        // ARRANGE
        let mut transport = MockTransport::new(vec![
            missing_srk_response(),
            create_primary_response(0x8000_0001),
            error_response(0x0000_0101),
            body_response(&[]),
        ]);

        // ACT
        let result = prepare(&mut transport);

        // ASSERT
        assert!(
            matches!(result, Err(Tpm2Error::TpmError(0x0000_0101))),
            "evict failures should be propagated"
        );
        assert_eq!(
            transport.command_codes(),
            vec![
                TPM2_CC_GET_CAPABILITY,
                TPM2_CC_CREATE_PRIMARY,
                TPM2_CC_EVICT_CONTROL,
                TPM2_CC_FLUSH_CONTEXT,
            ],
            "the transient SRK should be flushed when persistence fails"
        );
    }

    #[test]
    fn prepared_seal_does_not_check_srk_again() {
        // ARRANGE
        let mut transport = MockTransport::new(vec![present_srk_response(), create_response()]);
        let pcr = [0xAA; 32];
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let result = seal(&mut prepared, &[9], &pcr);

        // ASSERT
        let sealed = result.expect("seal should succeed");
        assert_eq!(sealed.blob.public(), &[3, 4], "public blob should match");
        assert_eq!(sealed.blob.private(), &[1, 2], "private blob should match");
        assert_eq!(
            sealed.policy_digest,
            compute_policy_digest(&pcr),
            "policy should match"
        );
        assert_eq!(
            transport.command_codes(),
            vec![TPM2_CC_GET_CAPABILITY, TPM2_CC_CREATE],
            "seal should not query the SRK after preparation"
        );
    }

    #[test]
    fn prepared_unseal_does_not_check_srk_again() {
        // ARRANGE
        let blob = Sealed::try_new(&[1], &[2]).expect("small sealed blob should be valid");
        let mut transport = MockTransport::new(vec![
            present_srk_response(),
            load_response(0x8000_0002),
            session_response(),
            body_response(&[]),
            unseal_response(&[0xAA]),
            body_response(&[]),
            body_response(&[]),
        ]);
        let mut out = [0_u8; 8];
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let result = unseal(&mut prepared, &blob, &TEST_NONCE, &mut out);

        // ASSERT
        let result = result.expect("data should unseal");
        assert_eq!(result, [0xAA].as_slice(), "data should unseal");
        assert_eq!(out, [0xAA, 0, 0, 0, 0, 0, 0, 0], "out should hold the data");
        assert_eq!(
            transport.command_codes(),
            vec![
                TPM2_CC_GET_CAPABILITY,
                TPM2_CC_LOAD,
                TPM2_CC_START_AUTH,
                TPM2_CC_POLICY_PCR,
                TPM2_CC_UNSEAL,
                TPM2_CC_FLUSH_CONTEXT,
                TPM2_CC_FLUSH_CONTEXT,
            ],
            "unseal should not query the SRK after preparation"
        );
    }

    #[test]
    fn one_prepared_serves_multiple_operations_without_srk_checks() {
        // ARRANGE
        let blob = Sealed::try_new(&[1], &[2]).expect("small sealed blob should be valid");
        let mut transport = MockTransport::new(vec![
            present_srk_response(),
            create_response(),
            load_response(0x8000_0002),
            session_response(),
            body_response(&[]),
            unseal_response(&[0xAA]),
            body_response(&[]),
            body_response(&[]),
            create_response(),
        ]);
        let mut out = [0_u8; 8];
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let first_seal = seal(&mut prepared, &[9], &[0xAA; 32]);
        let unsealed = unseal(&mut prepared, &blob, &TEST_NONCE, &mut out);
        let second_seal = seal(&mut prepared, &[8], &[0xBB; 32]);

        // ASSERT
        assert!(first_seal.is_ok(), "first seal should succeed");
        assert_eq!(
            unsealed.expect("unseal should succeed"),
            [0xAA].as_slice(),
            "unseal should return the sealed data"
        );
        assert!(second_seal.is_ok(), "second seal should succeed");
        assert_eq!(
            transport.command_codes(),
            vec![
                TPM2_CC_GET_CAPABILITY,
                TPM2_CC_CREATE,
                TPM2_CC_LOAD,
                TPM2_CC_START_AUTH,
                TPM2_CC_POLICY_PCR,
                TPM2_CC_UNSEAL,
                TPM2_CC_FLUSH_CONTEXT,
                TPM2_CC_FLUSH_CONTEXT,
                TPM2_CC_CREATE,
            ],
            "only preparation should query the SRK or consider creating it"
        );
    }

    #[test]
    fn seal_rejects_private_part_above_cap() {
        // ARRANGE
        let oversized_private = [0xCC_u8; 257];
        let public = [0xDD_u8; 2];
        let param_size = 2_usize
            .checked_add(oversized_private.len())
            .and_then(|size| size.checked_add(2 + public.len()))
            .expect("param size should fit usize");
        let mut create_body = Vec::new();
        create_body.extend_from_slice(&u32::try_from(param_size).ok().unwrap_or(0).to_be_bytes());
        create_body.extend_from_slice(&sized(&oversized_private));
        create_body.extend_from_slice(&sized(&public));
        let mut transport =
            MockTransport::new(vec![present_srk_response(), body_response(&create_body)]);
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let result = seal(&mut prepared, &[9], &[0xAA; 32]);

        // ASSERT
        assert!(
            matches!(result, Err(Tpm2Error::BufferTooLarge { max: 256, .. })),
            "private part above the cap should be rejected"
        );
    }

    #[test]
    fn seal_propagates_create_failure() {
        // ARRANGE
        let mut transport = MockTransport::new(vec![present_srk_response()]);
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let result = seal(&mut prepared, &[9], &[0xAA; 32]);

        // ASSERT
        assert!(result.is_err(), "missing create response should fail");
    }

    #[test]
    fn unseal_rejects_short_output_buffer_after_flushing() {
        // ARRANGE
        let blob = Sealed::try_new(&[1], &[2]).expect("small sealed blob should be valid");
        let mut transport = MockTransport::new(vec![
            present_srk_response(),
            load_response(0x8000_0002),
            session_response(),
            body_response(&[]),
            unseal_response(&[0xAA, 0xBB]),
            body_response(&[]),
            body_response(&[]),
        ]);
        let mut out = [0_u8; 1];
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let result = unseal(&mut prepared, &blob, &TEST_NONCE, &mut out);

        // ASSERT
        assert!(
            matches!(
                result,
                Err(Tpm2Error::OutputTooSmall {
                    needed: 2,
                    provided: 1
                })
            ),
            "short output buffer should report the needed and provided sizes"
        );
        assert_eq!(out, [0_u8; 1], "short output buffer should stay untouched");
        assert_eq!(
            transport.next_response, 7,
            "both handles should still be flushed"
        );
    }

    #[test]
    fn unseal_propagates_load_failure() {
        // ARRANGE
        let blob = Sealed::try_new(&[1], &[2]).expect("small sealed blob should be valid");
        let mut transport = MockTransport::new(vec![present_srk_response()]);
        let mut out = [0_u8; 8];
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let result = unseal(&mut prepared, &blob, &TEST_NONCE, &mut out);

        // ASSERT
        assert!(result.is_err(), "missing load response should fail");
    }

    #[test]
    fn unseal_propagates_policy_failure() {
        // ARRANGE
        let blob = Sealed::try_new(&[1], &[2]).expect("small sealed blob should be valid");
        let mut transport = MockTransport::new(vec![
            present_srk_response(),
            load_response(0x8000_0002),
            session_response(),
            error_response(0x0000_0101),
            body_response(&[]),
            body_response(&[]),
        ]);
        let mut out = [0_u8; 8];
        let mut prepared = prepare(&mut transport).expect("existing SRK should prepare");

        // ACT
        let result = unseal(&mut prepared, &blob, &TEST_NONCE, &mut out);

        // ASSERT
        assert!(result.is_err(), "policy failure should be propagated");
    }

    #[test]
    fn command_structs_provide_metadata() {
        // ASSERT
        assert_eq!(
            CreatePrimaryCommand::TAG,
            TPM2_ST_SESSIONS,
            "create primary tag should match"
        );
        assert_eq!(
            StartAuthCommand::COMMAND_CODE,
            TPM2_CC_START_AUTH,
            "start auth session code should match"
        );
    }
}
