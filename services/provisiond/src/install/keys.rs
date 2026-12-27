//! Install key material generation and LUKS key sealing.

use anyhow::Result;
use api::provision::install::Event;
use config::auth::State;
use luks_seal::tpm::SealResult;
use luks2::key::Passphrase;
use tokio::sync::mpsc;
use uki::measure::MeasuredSection;

use super::pki::{self, InstallResult, Server};
use super::volumes::PartitionInfo;

pub(super) struct PkiResult {
    pub(super) client_result: InstallResult,
    pub(super) auth_config: State,
    pub(super) server_pki: Server,
}

pub(super) async fn generate(
    admin_csr_pem: &str,
    progress: &mpsc::Sender<Event>,
) -> Result<(Passphrase, PkiResult)> {
    super::send_progress(progress, "Generating encryption keys").await;
    let luks_key = luks2::key::generate()?;

    super::send_progress(progress, "Generating PKI and signing CSR").await;
    let ca = pki::generate_ca()?;
    let server_pki = pki::generate_server_cert(&ca)?;
    let (client_result, auth_config) = pki::sign_admin_csr(admin_csr_pem, &ca)?;

    Ok((
        luks_key,
        PkiResult {
            client_result,
            auth_config,
            server_pki,
        },
    ))
}

pub(super) fn seal_luks_key(
    luks_key: &[u8],
    tpm_available: bool,
    partitions: &PartitionInfo,
    sections: &[MeasuredSection],
) -> Result<()> {
    if !tpm_available {
        println!("TPM2 unavailable, LUKS key written to ESP");

        return Ok(());
    }

    match luks_seal::tpm::seal(luks_key, sections)? {
        SealResult::Sealed(token) => {
            luks_seal::token::add_to_devices(&token, &[&partitions.state, &partitions.ephemeral])?;
            println!("LUKS key sealed to TPM2 with PCR#11 values");

            Ok(())
        }
        SealResult::EspKey => {
            anyhow::bail!("TPM available but seal returned EspKey")
        }
    }
}
