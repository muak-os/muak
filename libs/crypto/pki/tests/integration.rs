#[cfg(test)]
mod tests {
    #![expect(
        clippy::panic_in_result_fn,
        reason = "tests keep assertions readable alongside fallible setup"
    )]

    use core::str::FromStr as _;
    use core::time::Duration;

    use const_oid::db::rfc5280::{ID_KP_CLIENT_AUTH, ID_KP_SERVER_AUTH};
    use const_oid::db::rfc5912::{ECDSA_WITH_SHA_384, SECP_384_R_1};
    use der::asn1::{Any, BitString};
    use der::pem::LineEnding;
    use der::{Decode as _, DecodePem as _, EncodePem as _};
    use pki::error::{PkiError, Result};
    use pki::key::{Signature, Signer};
    use pki::profile::{Ca, Client, Server};
    use pki::{cert, csr, pem, serial};
    use signature::{Keypair as _, Signer as _};
    use spki::{
        DynSignatureAlgorithmIdentifier as _, EncodePublicKey as _,
        SignatureBitStringEncoding as _, SubjectPublicKeyInfoOwned,
    };
    use x509_cert::Certificate;
    use x509_cert::builder::profile::BuilderProfile;
    use x509_cert::builder::{Builder as _, CertificateBuilder};
    use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, SubjectAltName};
    use x509_cert::name::Name;
    use x509_cert::request::CertReq;
    use x509_cert::time::Validity;

    const P256_CSR_DER: &[u8] = &[
        0x30, 0x81, 0xd7, 0x30, 0x7f, 0x02, 0x01, 0x00, 0x30, 0x1d, 0x31, 0x1b, 0x30, 0x19, 0x06,
        0x03, 0x55, 0x04, 0x03, 0x0c, 0x12, 0x70, 0x32, 0x35, 0x36, 0x2d, 0x63, 0x6c, 0x69, 0x65,
        0x6e, 0x74, 0x2c, 0x4f, 0x3d, 0x4d, 0x75, 0x61, 0x6b, 0x30, 0x59, 0x30, 0x13, 0x06, 0x07,
        0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03,
        0x01, 0x07, 0x03, 0x42, 0x00, 0x04, 0x10, 0xa7, 0x8d, 0xcd, 0xf6, 0xd0, 0x9b, 0x00, 0x9f,
        0x9d, 0x41, 0x9f, 0xb8, 0x33, 0xeb, 0x68, 0xf8, 0x2c, 0x67, 0x7f, 0x2d, 0x86, 0xac, 0x7f,
        0x6e, 0xd5, 0x70, 0x49, 0x00, 0xc4, 0x72, 0xbb, 0xd6, 0xe7, 0xc7, 0x12, 0xf7, 0x19, 0x6d,
        0xf2, 0x2a, 0xf8, 0xd1, 0xf7, 0xd5, 0x54, 0xbf, 0x54, 0x9a, 0xda, 0xfa, 0x63, 0xf6, 0x23,
        0xfb, 0xc0, 0x8d, 0xe5, 0xae, 0x05, 0xa2, 0x8e, 0x63, 0x3a, 0xa0, 0x00, 0x30, 0x0a, 0x06,
        0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x03, 0x48, 0x00, 0x30, 0x45, 0x02,
        0x20, 0x3a, 0xf3, 0x02, 0xb7, 0x7a, 0x5c, 0xf6, 0xd4, 0x28, 0x75, 0x6a, 0xa5, 0xb0, 0xae,
        0x4f, 0x06, 0x9f, 0x81, 0xa2, 0x54, 0x96, 0xf2, 0x20, 0xdf, 0x1d, 0x3f, 0x60, 0x1e, 0x01,
        0x85, 0xae, 0x14, 0x02, 0x21, 0x00, 0xad, 0x9b, 0x3f, 0x8c, 0xfa, 0x4e, 0x7f, 0x1f, 0x6a,
        0x3b, 0x83, 0x70, 0x10, 0x16, 0x6d, 0x9d, 0x05, 0x13, 0x43, 0x7a, 0x31, 0x6e, 0xa7, 0x36,
        0x9e, 0xf4, 0x2d, 0xba, 0x82, 0xec, 0x31, 0x79,
    ];

    const P256_PKCS8_DER: &[u8] = &[
        0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d,
        0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x04, 0x6d, 0x30,
        0x6b, 0x02, 0x01, 0x01, 0x04, 0x20, 0xf6, 0xfe, 0x16, 0xf9, 0x00, 0x1d, 0x79, 0x4c, 0xde,
        0x3d, 0x7c, 0x99, 0x9d, 0xf4, 0x14, 0xb3, 0x12, 0xc9, 0x6b, 0x17, 0x2e, 0x1c, 0x1c, 0x52,
        0x85, 0x0d, 0xab, 0x26, 0x2a, 0x87, 0xc5, 0xad, 0xa1, 0x44, 0x03, 0x42, 0x00, 0x04, 0xec,
        0x71, 0x2b, 0x18, 0xce, 0x91, 0xfd, 0x46, 0xe6, 0xac, 0xf4, 0xea, 0x69, 0x89, 0x6d, 0x9b,
        0xe1, 0x58, 0x90, 0x40, 0xc6, 0x4d, 0x85, 0xfa, 0xc5, 0x9a, 0x85, 0xe4, 0xe5, 0xf2, 0xec,
        0x56, 0x06, 0x1f, 0x21, 0x69, 0xe2, 0x0e, 0x3c, 0x00, 0x04, 0x6d, 0xa2, 0x33, 0x04, 0x5c,
        0xe4, 0x26, 0x2a, 0xa7, 0x6e, 0x07, 0xd8, 0x63, 0x6d, 0x89, 0xd5, 0x72, 0x4e, 0x66, 0xa4,
        0xf3, 0xe4, 0xbe,
    ];

    fn make_test_ca() -> Result<(String, String, Signer, Certificate)> {
        let (signer, cert) = cert::generate_ca("Test CA", "Test")?;
        let cert_pem = cert.to_pem(LineEnding::LF)?;
        let key_pem = pem::encode_pkcs8(signer.pkcs8_der())?;
        Ok((key_pem, cert_pem, signer, cert))
    }

    fn make_csr_test_ca() -> Result<(String, Certificate)> {
        let (signer, certificate) = cert::generate_ca("CSR Test CA", "Test")?;
        Ok((pem::encode_pkcs8(signer.pkcs8_der())?, certificate))
    }

    #[test]
    fn public_api_generate_ca_and_server_cert() -> Result<()> {
        // ARRANGE
        let (ca_key_pem, ca_cert_pem, ca_signer, ca_cert) = make_test_ca()?;

        // ACT
        let (server_key, server_cert) =
            cert::generate_server("test-server", "Test", &ca_signer, &ca_cert)?;
        let server_cert_pem = server_cert.to_pem(LineEnding::LF)?;
        let server_key_pem = pem::encode_pkcs8(server_key.pkcs8_der())?;
        let fingerprint = cert::compute_fingerprint(&server_cert)?;

        // ASSERT
        assert!(ca_cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(ca_key_pem.contains("BEGIN PRIVATE KEY"));
        assert!(server_cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(server_key_pem.contains("BEGIN PRIVATE KEY"));
        assert_eq!(fingerprint.len(), 64);

        Ok(())
    }

    #[test]
    fn public_api_generate_and_sign_csr() -> Result<()> {
        // ARRANGE
        let (ca_key_pem, _, _, ca_cert) = make_test_ca()?;
        let (key_pem, csr_pem) = csr::generate("test-client", "Test")?;
        let csr_fp = csr::compute_fingerprint(&csr_pem)?;

        // ACT
        let (cert, cert_fp) = csr::sign(&csr_pem, &ca_key_pem, &ca_cert)?;
        let cert_pem = cert.to_pem(LineEnding::LF)?;

        // ASSERT
        assert_ne!(key_pem, "");
        assert_ne!(csr_pem, "");
        assert_eq!(csr_fp.len(), 64);
        assert_eq!(cert_fp.len(), 64);
        assert!(cert_pem.contains("BEGIN CERTIFICATE"));

        Ok(())
    }

    #[test]
    fn public_api_load_ca_from_pem() -> Result<()> {
        // ARRANGE
        let (ca_key_pem, ca_cert_pem, _, _) = make_test_ca()?;
        let loaded_cert = Certificate::from_pem(&ca_cert_pem)?;
        let (_, csr_pem) = csr::generate("test-client", "Test")?;

        // ACT
        let (_, fp) = csr::sign(&csr_pem, &ca_key_pem, &loaded_cert)?;

        // ASSERT
        assert_eq!(fp.len(), 64);

        Ok(())
    }

    #[test]
    fn cert_generate_ca_certificate_is_self_signed_ca() -> Result<()> {
        // ARRANGE
        let common_name = "Test CA";

        // ACT
        let (_signer, certificate) = cert::generate_ca(common_name, "Test")?;

        // ASSERT
        assert_eq!(
            certificate.tbs_certificate().issuer(),
            certificate.tbs_certificate().subject()
        );
        let (_, constraints) = certificate
            .tbs_certificate()
            .get_extension::<BasicConstraints>()?
            .ok_or(PkiError::CsrVerification)?;
        assert!(constraints.ca);

        Ok(())
    }

    #[test]
    fn cert_generate_server_certificate_sets_server_extensions() -> Result<()> {
        // ARRANGE
        let (ca_signer, ca_certificate) = cert::generate_ca("Test CA", "Test")?;

        // ACT
        let (_server_signer, server_certificate) =
            cert::generate_server("test-server", "Test", &ca_signer, &ca_certificate)?;

        // ASSERT
        let (_, constraints) = server_certificate
            .tbs_certificate()
            .get_extension::<BasicConstraints>()?
            .ok_or(PkiError::CsrVerification)?;
        let (_, san) = server_certificate
            .tbs_certificate()
            .get_extension::<SubjectAltName>()?
            .ok_or(PkiError::CsrVerification)?;
        let (_, eku) = server_certificate
            .tbs_certificate()
            .get_extension::<ExtendedKeyUsage>()?
            .ok_or(PkiError::CsrVerification)?;
        assert!(!constraints.ca);
        assert_eq!(san.0.len(), 2);
        assert!(eku.0.contains(&ID_KP_SERVER_AUTH));

        Ok(())
    }

    #[test]
    fn cert_compute_cert_fingerprint_is_stable() -> Result<()> {
        // ARRANGE
        let (_signer, certificate) = cert::generate_ca("Fingerprint CA", "Test")?;

        // ACT
        let fingerprint_a = cert::compute_fingerprint(&certificate)?;
        let fingerprint_b = cert::compute_fingerprint(&certificate)?;

        // ASSERT
        assert_eq!(fingerprint_a, fingerprint_b);
        assert_eq!(fingerprint_a.len(), 64);

        Ok(())
    }

    #[test]
    fn cert_generate_ca_certificate_rejects_invalid_common_name() {
        // ARRANGE
        let common_name = "foo+";

        // ACT
        let result = cert::generate_ca(common_name, "Test");

        // ASSERT
        let _error = result.map(|_| ()).unwrap_err();
    }

    #[test]
    fn cert_generate_server_certificate_rejects_invalid_common_name() -> Result<()> {
        // ARRANGE
        let (ca_signer, ca_certificate) = cert::generate_ca("Test CA", "Test")?;

        // ACT
        let result = cert::generate_server("foo+", "Test", &ca_signer, &ca_certificate);

        // ASSERT
        let _error = result.map(|_| ()).unwrap_err();

        Ok(())
    }

    #[test]
    fn csr_generate_and_sign_produce_client_certificate() -> Result<()> {
        // ARRANGE
        let (ca_key_pem, ca_certificate) = make_csr_test_ca()?;
        let (_client_key_pem, csr_pem) = csr::generate("client-1", "Test")?;

        // ACT
        let (certificate, fingerprint) = csr::sign(&csr_pem, &ca_key_pem, &ca_certificate)?;

        // ASSERT
        let (_, eku) = certificate
            .tbs_certificate()
            .get_extension::<ExtendedKeyUsage>()?
            .ok_or(PkiError::CsrVerification)?;
        assert_eq!(fingerprint.len(), 64);
        assert_eq!(eku.0.len(), 1);
        assert_eq!(certificate.signature_algorithm().oid, ECDSA_WITH_SHA_384);
        assert_eq!(
            certificate.tbs_certificate().signature().oid,
            ECDSA_WITH_SHA_384
        );

        Ok(())
    }

    #[test]
    fn csr_sign_rejects_p256_csr() -> Result<()> {
        // ARRANGE
        let (ca_key_pem, ca_certificate) = make_csr_test_ca()?;
        let csr_pem = CertReq::from_der(P256_CSR_DER)?.to_pem(LineEnding::LF)?;

        // ACT
        let result = csr::sign(&csr_pem, &ca_key_pem, &ca_certificate);

        // ASSERT
        assert!(matches!(result, Err(PkiError::CsrVerification)));

        Ok(())
    }

    #[test]
    fn csr_sign_rejects_tampered_signature() -> Result<()> {
        // ARRANGE
        let (ca_key_pem, ca_certificate) = make_csr_test_ca()?;
        let (_client_key_pem, csr_pem) = csr::generate("client-2", "Test")?;
        let mut request = CertReq::from_pem(&csr_pem)?;
        let mut signature_bytes = request
            .signature
            .as_bytes()
            .ok_or(PkiError::CsrVerification)?
            .to_vec();
        let last_byte = signature_bytes
            .last_mut()
            .ok_or(PkiError::CsrVerification)?;
        *last_byte ^= 0x01;
        request.signature = BitString::from_bytes(&signature_bytes)?;
        let tampered_csr_pem = request.to_pem(LineEnding::LF)?;

        // ACT
        let result = csr::sign(&tampered_csr_pem, &ca_key_pem, &ca_certificate);

        // ASSERT
        assert!(matches!(result, Err(PkiError::CsrVerification)));

        Ok(())
    }

    #[test]
    fn csr_sign_rejects_invalid_ca_key_pem() -> Result<()> {
        // ARRANGE
        let (_ca_key_pem, ca_certificate) = make_csr_test_ca()?;
        let (_client_key_pem, csr_pem) = csr::generate("client-3", "Test")?;

        // ACT
        let result = csr::sign(
            &csr_pem,
            "-----BEGIN PRIVATE KEY-----\ninvalid\n-----END PRIVATE KEY-----\n",
            &ca_certificate,
        );

        // ASSERT
        assert!(matches!(
            result,
            Err(PkiError::Der(_) | PkiError::InvalidKeyEncoding)
        ));

        Ok(())
    }

    #[test]
    fn csr_compute_fingerprint_rejects_invalid_pem() {
        // ARRANGE
        let invalid_csr_pem =
            "-----BEGIN CERTIFICATE REQUEST-----\ninvalid\n-----END CERTIFICATE REQUEST-----\n";

        // ACT
        let result = csr::compute_fingerprint(invalid_csr_pem);

        // ASSERT
        let _error = result.unwrap_err();
    }

    #[test]
    fn csr_generate_rejects_invalid_common_name() {
        // ARRANGE
        let common_name = "foo+";

        // ACT
        let result = csr::generate(common_name, "Test");

        // ASSERT
        let _error = result.unwrap_err();
    }

    #[test]
    fn key_generate_and_reload_preserves_public_key() -> Result<()> {
        // ARRANGE
        let signer = Signer::generate()?;

        // ACT
        let reloaded_signer = Signer::from_pkcs8_der(signer.pkcs8_der())?;

        // ASSERT
        assert_eq!(
            signer.public_key_bytes(),
            reloaded_signer.public_key_bytes()
        );

        Ok(())
    }

    #[test]
    fn key_verifying_key_and_signature_algorithm_encode_as_expected() -> Result<()> {
        // ARRANGE
        let signer = Signer::generate()?;

        // ACT
        let public_key_document = signer.verifying_key().to_public_key_der()?;
        let algorithm_identifier = signer.signature_algorithm_identifier()?;

        // ASSERT
        let spki = SubjectPublicKeyInfoOwned::from_der(public_key_document.as_bytes())?;
        assert_eq!(spki.algorithm.parameters, Some(Any::from(&SECP_384_R_1)));
        assert_eq!(algorithm_identifier.oid, ECDSA_WITH_SHA_384);

        Ok(())
    }

    #[test]
    fn key_signer_produces_non_empty_signature() -> Result<()> {
        // ARRANGE
        let signer = Signer::generate()?;

        // ACT
        let signature = signer
            .try_sign(b"message")
            .map_err(|_sign_error| PkiError::KeyGeneration)?;

        // ASSERT
        assert_ne!(signature.0, b"");
        assert_ne!(signature.to_bitstring()?.raw_bytes(), []);

        Ok(())
    }

    #[test]
    fn key_from_pkcs8_der_rejects_invalid_bytes() {
        // ARRANGE
        let invalid_pkcs8_der = [0_u8; 8];

        // ACT
        let result = Signer::from_pkcs8_der(&invalid_pkcs8_der);

        // ASSERT
        assert!(matches!(result, Err(PkiError::InvalidKeyEncoding)));
    }

    #[test]
    fn key_from_pkcs8_der_rejects_p256_key() {
        // ARRANGE
        let p256_pkcs8_der = P256_PKCS8_DER;

        // ACT
        let result = Signer::from_pkcs8_der(p256_pkcs8_der);

        // ASSERT
        assert!(matches!(result, Err(PkiError::InvalidKeyEncoding)));
    }

    #[test]
    fn key_signature_bitstring_contains_original_bytes() -> Result<()> {
        // ARRANGE
        let signature = Signature(vec![1, 2, 3, 4]);

        // ACT
        let bitstring = signature.to_bitstring()?;

        // ASSERT
        assert_eq!(bitstring.raw_bytes(), &[1, 2, 3, 4]);

        Ok(())
    }

    fn build_server_certificate(dns_names: Vec<String>) -> Result<Certificate> {
        let (ca_signer, ca_certificate) = cert::generate_ca("Profile Test CA", "Test")?;
        let server_signer = Signer::generate()?;
        let profile = Server {
            issuer: ca_certificate.tbs_certificate().subject().clone(),
            subject: Name::from_str("CN=server-profile,O=Test")?,
            dns_names,
        };
        let serial = serial::generate()?;
        let validity = Validity::from_now(Duration::from_secs(cert::CERT_VALIDITY_SECS))?;
        let spki = serial::signer_spki(&server_signer)?;
        Ok(CertificateBuilder::new(profile, serial, validity, spki)?
            .build::<_, Signature>(&ca_signer)?)
    }

    #[test]
    fn profile_server_profile_without_dns_names_omits_san_extension() -> Result<()> {
        // ARRANGE
        let dns_names = Vec::new();

        // ACT
        let certificate = build_server_certificate(dns_names)?;

        // ASSERT
        assert!(
            certificate
                .tbs_certificate()
                .get_extension::<SubjectAltName>()?
                .is_none()
        );

        Ok(())
    }

    #[test]
    fn profile_server_profile_with_only_invalid_dns_names_omits_san_extension() -> Result<()> {
        // ARRANGE
        let dns_names = vec!["bad-\u{0100}".to_owned()];

        // ACT
        let certificate = build_server_certificate(dns_names)?;

        // ASSERT
        assert!(
            certificate
                .tbs_certificate()
                .get_extension::<SubjectAltName>()?
                .is_none()
        );

        Ok(())
    }

    #[test]
    fn profile_ca_and_client_profile_subject_and_issuer_accessors_return_expected_names()
    -> Result<()> {
        // ARRANGE
        let subject = Name::from_str("CN=profile-subject,O=Test")?;
        let issuer = Name::from_str("CN=profile-issuer,O=Test")?;
        let ca_profile = Ca {
            subject: subject.clone(),
        };
        let client_profile = Client {
            issuer: issuer.clone(),
            subject: subject.clone(),
        };

        // ACT
        let ca_issuer = BuilderProfile::get_issuer(&ca_profile, &subject);
        let ca_subject = BuilderProfile::get_subject(&ca_profile);
        let client_issuer = BuilderProfile::get_issuer(&client_profile, &subject);
        let client_subject = BuilderProfile::get_subject(&client_profile);

        // ASSERT
        assert_eq!(ca_issuer, subject);
        assert_eq!(ca_subject, subject);
        assert_eq!(client_issuer, issuer);
        assert_eq!(client_subject, subject);

        Ok(())
    }

    #[test]
    fn profile_client_profile_builds_client_auth_extended_key_usage() -> Result<()> {
        // ARRANGE
        let (ca_signer, ca_certificate) = cert::generate_ca("Profile Test CA", "Test")?;
        let client_signer = Signer::generate()?;
        let profile = Client {
            issuer: ca_certificate.tbs_certificate().subject().clone(),
            subject: Name::from_str("CN=client-profile,O=Test")?,
        };
        let serial = serial::generate()?;
        let validity = Validity::from_now(Duration::from_secs(cert::CERT_VALIDITY_SECS))?;
        let spki = serial::signer_spki(&client_signer)?;

        // ACT
        let certificate = CertificateBuilder::new(profile, serial, validity, spki)?
            .build::<_, Signature>(&ca_signer)?;

        // ASSERT
        let eku = certificate
            .tbs_certificate()
            .get_extension::<ExtendedKeyUsage>()?
            .ok_or(PkiError::CsrVerification)?;
        assert_eq!(eku.1.0, vec![ID_KP_CLIENT_AUTH]);

        Ok(())
    }

    #[test]
    fn profile_server_profile_builds_server_auth_extended_key_usage() -> Result<()> {
        // ARRANGE
        let dns_names = vec!["server.example".to_owned()];

        // ACT
        let certificate = build_server_certificate(dns_names)?;

        // ASSERT
        let eku = certificate
            .tbs_certificate()
            .get_extension::<ExtendedKeyUsage>()?
            .ok_or(PkiError::CsrVerification)?;
        assert_eq!(eku.1.0, vec![ID_KP_SERVER_AUTH]);

        Ok(())
    }

    #[test]
    fn util_pem_roundtrip_and_signer_loading_work() -> Result<()> {
        // ARRANGE
        let signer = Signer::generate()?;

        // ACT
        let pem_doc = pem::encode_pkcs8(signer.pkcs8_der())?;
        let der = pem::decode_pkcs8(&pem_doc)?;
        let loaded_signer = pem::load_signer(&pem_doc)?;

        // ASSERT
        assert_eq!(der, signer.pkcs8_der());
        assert_eq!(loaded_signer.public_key_bytes(), signer.public_key_bytes());

        Ok(())
    }

    #[test]
    fn util_get_spki_and_generate_serial_return_non_empty_values() -> Result<()> {
        // ARRANGE
        let signer = Signer::generate()?;

        // ACT
        let spki = serial::signer_spki(&signer)?;
        let serial = serial::generate()?;

        // ASSERT
        assert_ne!(spki.subject_public_key.raw_bytes(), []);
        assert_ne!(serial.as_bytes(), []);

        Ok(())
    }

    #[test]
    fn util_invalid_pem_inputs_are_rejected() {
        // ARRANGE
        let invalid_pem = "-----BEGIN PRIVATE KEY-----\ninvalid\n-----END PRIVATE KEY-----\n";

        // ACT
        let der_result = pem::decode_pkcs8(invalid_pem);
        let signer_result = pem::load_signer(invalid_pem);

        // ASSERT
        let _der_error = der_result.unwrap_err();
        let _signer_error = signer_result.map(|_| ()).unwrap_err();
    }
}
