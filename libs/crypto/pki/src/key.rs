//! ECDSA signer implementation wrapping `p384` for use with x509-cert.

extern crate alloc;

use alloc::vec::Vec;
use core::result;

use const_oid::ObjectIdentifier;
use const_oid::db::rfc5912::{ECDSA_WITH_SHA_384, SECP_384_R_1};
use der::asn1::{Any, BitString};
use getrandom::SysRng;
use p384::ecdsa::{Signature as EcdsaSignature, SigningKey};
use p384::elliptic_curve::Generate as _;
use p384::elliptic_curve::pkcs8::{DecodePrivateKey as _, EncodePrivateKey as _};
use p384::elliptic_curve::sec1::ToSec1Point as _;
use spki::AlgorithmIdentifierOwned;
use zeroize::Zeroizing;

use crate::error::{PkiError, Result};

const ECDSA_WITH_SHA384_OID: ObjectIdentifier = ECDSA_WITH_SHA_384;
const EC_PUBLIC_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const SECP384R1_OID: ObjectIdentifier = SECP_384_R_1;

// Uncompressed SEC1 point length for P-384 (`0x04 || X || Y`).
const UNCOMPRESSED_POINT_LEN: usize = 97;

/// Wrapper around `p384`'s `SigningKey` that implements `RustCrypto` traits.
pub struct Signer {
    key: SigningKey,
    pkcs8_der: Zeroizing<Vec<u8>>,
    public_key: [u8; UNCOMPRESSED_POINT_LEN],
}

impl Signer {
    /// Creates a new ECDSA signer by generating a fresh P-384 key pair.
    ///
    /// # Errors
    ///
    /// Returns an error if PKCS#8 key encoding fails.
    pub fn generate() -> Result<Self> {
        let key = SigningKey::try_generate_from_rng(&mut SysRng)
            .map_err(|_error| PkiError::KeyGeneration)?;
        let document = key
            .to_pkcs8_der()
            .map_err(|_error| PkiError::KeyGeneration)?;
        let pkcs8_der = Zeroizing::new(document.as_bytes().to_vec());
        let public_key = Self::encode_public_key(&key);

        Ok(Self {
            key,
            pkcs8_der,
            public_key,
        })
    }

    /// Creates a signer from an existing PKCS#8 DER-encoded private key.
    ///
    /// # Errors
    ///
    /// Returns an error if the provided DER bytes do not encode a valid P-384
    /// PKCS#8 private key.
    pub fn from_pkcs8_der(pkcs8_der: &[u8]) -> Result<Self> {
        let key = SigningKey::from_pkcs8_der(pkcs8_der)
            .map_err(|_key_error| PkiError::InvalidKeyEncoding)?;
        let public_key = Self::encode_public_key(&key);

        Ok(Self {
            key,
            pkcs8_der: Zeroizing::new(pkcs8_der.to_vec()),
            public_key,
        })
    }

    /// Returns the PKCS#8 DER-encoded private key.
    #[must_use = "callers need the key bytes to sign"]
    pub fn pkcs8_der(&self) -> &[u8] {
        &self.pkcs8_der
    }

    /// Returns the public key in uncompressed point format.
    #[must_use = "callers need the public key to build the certificate"]
    pub const fn public_key_bytes(&self) -> &[u8] {
        &self.public_key
    }

    fn encode_public_key(key: &SigningKey) -> [u8; UNCOMPRESSED_POINT_LEN] {
        let point = key.verifying_key().as_affine().to_sec1_point(false);
        let bytes = point.as_bytes();
        debug_assert_eq!(
            bytes.len(),
            UNCOMPRESSED_POINT_LEN,
            "P-384 uncompressed SEC1 point must be 97 bytes"
        );

        let mut public_key = [0_u8; UNCOMPRESSED_POINT_LEN];
        public_key.copy_from_slice(bytes);
        public_key
    }
}

/// Public key wrapper for the ECDSA signer.
#[derive(Clone)]
pub struct Verifier {
    public_key_bytes: [u8; UNCOMPRESSED_POINT_LEN],
}

impl Verifier {
    pub(crate) fn subject_public_key_info(&self) -> der::Result<spki::SubjectPublicKeyInfoOwned> {
        BitString::from_bytes(&self.public_key_bytes).map(|subject_public_key| {
            spki::SubjectPublicKeyInfo {
                algorithm: algorithm_id(),
                subject_public_key,
            }
        })
    }
}

impl spki::EncodePublicKey for Verifier {
    fn to_public_key_der(&self) -> spki::Result<spki::Document> {
        let spki = self.subject_public_key_info()?;
        spki::Document::try_from(&spki)
    }
}

impl signature::Keypair for Signer {
    type VerifyingKey = Verifier;

    fn verifying_key(&self) -> Self::VerifyingKey {
        Verifier {
            public_key_bytes: self.public_key,
        }
    }
}

impl spki::DynSignatureAlgorithmIdentifier for Signer {
    fn signature_algorithm_identifier(&self) -> spki::Result<AlgorithmIdentifierOwned> {
        Ok(AlgorithmIdentifierOwned {
            oid: ECDSA_WITH_SHA384_OID,
            parameters: None,
        })
    }
}

/// ECDSA signature wrapper for x509-cert.
pub struct Signature(pub Vec<u8>);

impl spki::SignatureBitStringEncoding for Signature {
    fn to_bitstring(&self) -> der::Result<BitString> {
        BitString::from_bytes(&self.0)
    }
}

impl signature::Signer<Signature> for Signer {
    fn try_sign(&self, msg: &[u8]) -> result::Result<Signature, signature::Error> {
        let signature: EcdsaSignature = self.key.sign(msg);

        Ok(Signature(signature.to_der().as_ref().to_vec()))
    }
}

fn algorithm_id() -> spki::AlgorithmIdentifier<Any> {
    spki::AlgorithmIdentifier {
        oid: EC_PUBLIC_OID,
        parameters: Some(Any::from(&SECP384R1_OID)),
    }
}

#[cfg(test)]
mod tests {
    use p384::ecdsa::VerifyingKey;
    use signature::{Signer as _, Verifier as _};

    use super::*;

    // PKCS#8 DER of a P-384 key generated with
    // `openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-384` followed by
    // `openssl pkcs8 -topk8 -nocrypt -outform DER`.
    const COMPAT_PKCS8_DER: &[u8] = &[
        0x30, 0x81, 0xb6, 0x02, 0x01, 0x00, 0x30, 0x10, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d,
        0x02, 0x01, 0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22, 0x04, 0x81, 0x9e, 0x30, 0x81, 0x9b,
        0x02, 0x01, 0x01, 0x04, 0x30, 0xe3, 0xe0, 0x9a, 0x5b, 0xf5, 0x1c, 0xbd, 0xbf, 0xb7, 0xcb,
        0xd1, 0x01, 0x4a, 0x28, 0xe7, 0x0f, 0x5e, 0xfa, 0x15, 0xbb, 0x03, 0x14, 0xf6, 0x59, 0x96,
        0x6a, 0xb3, 0xab, 0xcd, 0xba, 0x42, 0x30, 0x3c, 0x95, 0xaf, 0x29, 0xdb, 0xd8, 0x57, 0xaf,
        0x1f, 0x7d, 0xd6, 0x0d, 0x6d, 0x77, 0x07, 0xfc, 0xa1, 0x64, 0x03, 0x62, 0x00, 0x04, 0x62,
        0xd6, 0xba, 0x4a, 0xe9, 0x0f, 0x0c, 0xe0, 0x93, 0x5a, 0xa2, 0xa7, 0x11, 0xc4, 0x27, 0xd2,
        0xc4, 0xa4, 0xae, 0x12, 0x79, 0x48, 0xb4, 0xde, 0x1d, 0x7b, 0x56, 0x6c, 0x74, 0x6e, 0x0e,
        0x92, 0xc7, 0x32, 0xa1, 0x15, 0x1c, 0x36, 0x7e, 0x6d, 0x1d, 0x93, 0x43, 0xd1, 0x74, 0x6f,
        0xc8, 0xcb, 0x0e, 0xbd, 0xc8, 0x56, 0xc8, 0x7a, 0xef, 0x30, 0x52, 0x8c, 0xf7, 0x98, 0x14,
        0x4a, 0xab, 0xcb, 0xa1, 0xfc, 0xfa, 0x5d, 0xf8, 0xe0, 0x66, 0x61, 0x4f, 0x27, 0x07, 0xa6,
        0xfb, 0xf1, 0xd5, 0x4a, 0x5d, 0x7d, 0xfe, 0xbe, 0xc6, 0x5b, 0xcf, 0x2c, 0xc4, 0x0e, 0x40,
        0x0c, 0xb9, 0xd9, 0x7c, 0xdd,
    ];

    // ASN.1 DER ECDSA-SHA384 signature over b"ring compat test vector" produced
    // with `openssl dgst -sha384 -sign`.
    const COMPAT_OPENSSL_SIG_DER: &[u8] = &[
        0x30, 0x66, 0x02, 0x31, 0x00, 0xc4, 0x40, 0x9b, 0x98, 0xe8, 0x28, 0x57, 0x94, 0x4c, 0xb0,
        0x53, 0xb0, 0x0a, 0xe5, 0x06, 0x56, 0x38, 0x9a, 0x51, 0xe3, 0x69, 0x0d, 0xb7, 0xdc, 0x61,
        0x97, 0x7a, 0xde, 0x90, 0x16, 0x8a, 0x47, 0xe3, 0xd6, 0x36, 0xf9, 0xf1, 0xd9, 0x1a, 0xdb,
        0x20, 0xcc, 0x10, 0xca, 0xc1, 0xac, 0x28, 0x77, 0x02, 0x31, 0x00, 0xde, 0x52, 0x6c, 0xf5,
        0xa0, 0x28, 0x70, 0x2d, 0x61, 0xe5, 0x71, 0x98, 0xe5, 0xfb, 0xa3, 0xf8, 0x6e, 0x56, 0x2c,
        0x36, 0xe8, 0x21, 0x47, 0x7a, 0x7e, 0x0f, 0xfb, 0xed, 0x58, 0xfd, 0xfc, 0x4b, 0xe6, 0x21,
        0xd4, 0x50, 0x67, 0x24, 0x1b, 0x3a, 0xb1, 0xd2, 0x47, 0xa9, 0x24, 0x6f, 0x4c, 0x1b,
    ];

    const COMPAT_MESSAGE: &[u8] = b"ring compat test vector";

    #[test]
    fn signer_generates_and_round_trips_pkcs8() {
        // ARRANGE
        let signer = Signer::generate().expect("generate signer");

        // ACT
        let pkcs8 = signer.pkcs8_der().to_vec();
        let reloaded = Signer::from_pkcs8_der(&pkcs8).expect("reload PKCS#8");

        // ASSERT
        assert_eq!(signer.public_key_bytes(), reloaded.public_key_bytes());
        assert_eq!(UNCOMPRESSED_POINT_LEN, signer.public_key_bytes().len());
    }

    #[test]
    fn verifier_accepts_openssl_signature() {
        // ARRANGE
        let signer = Signer::from_pkcs8_der(COMPAT_PKCS8_DER).expect("load compat key");
        let signature = EcdsaSignature::from_der(COMPAT_OPENSSL_SIG_DER)
            .expect("parse OpenSSL ASN.1 DER signature");
        let verifying_key = VerifyingKey::from_sec1_bytes(signer.public_key_bytes())
            .expect("parse public key point");

        // ACT
        let result = verifying_key.verify(COMPAT_MESSAGE, &signature);

        // ASSERT
        result.expect("OpenSSL-produced signature must verify (cross-implementation compat)");
    }

    #[test]
    fn signer_output_verifies_and_rejects_tampering() {
        // ARRANGE
        let signer = Signer::from_pkcs8_der(COMPAT_PKCS8_DER).expect("load compat key");

        // ACT
        let signature = signer
            .try_sign(COMPAT_MESSAGE)
            .expect("sign compat message");
        let verifying_key = VerifyingKey::from_sec1_bytes(signer.public_key_bytes())
            .expect("parse public key point");
        let parsed = EcdsaSignature::from_der(&signature.0).expect("parse ASN.1 DER signature");
        let tampered = EcdsaSignature::from_der(&{
            let mut bytes = signature.0;
            let last = bytes.last_mut().expect("non-empty signature");
            *last ^= 0x01;
            bytes
        })
        .expect("parse tampered ASN.1 DER signature");

        // ASSERT
        verifying_key
            .verify(COMPAT_MESSAGE, &parsed)
            .expect("self-produced signature must verify");
        assert!(
            verifying_key.verify(COMPAT_MESSAGE, &tampered).is_err(),
            "tampered signature must not verify"
        );
    }

    #[test]
    fn from_pkcs8_der_rejects_invalid_key() {
        // ARRANGE
        let invalid = b"not-a-private-key";

        // ACT
        let result = Signer::from_pkcs8_der(invalid);

        // ASSERT
        result.err().expect("invalid key should fail");
    }
}
