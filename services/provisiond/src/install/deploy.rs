use std::fs::File;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use config::system::release;
use fs_atomic_linux::{AllowOverwrite, AtomicFile};
use luks2::key::Passphrase;
use sbolt::keys::SigningPair;
use sbolt::keys::hierarchy::Bundle;
use uki::measure::MeasuredSection;
use wizard::artifact::Artifact;
use wizard::domain::profile::Profile;
use wizard::request::Request;

use crate::efi;

/// Deploys the UKI to the EFI partition on a blocking thread.
pub(super) async fn spawn(
    efi_part: String,
    release: release::Config,
    install_profile: Profile,
    luks_key: Passphrase,
    tpm_available: bool,
    sb_hierarchy: Option<Bundle>,
) -> Result<(Vec<MeasuredSection>, Option<Bundle>)> {
    tokio::task::spawn_blocking(move || {
        run(
            &efi_part,
            &release,
            &install_profile,
            &luks_key,
            tpm_available,
            sb_hierarchy,
        )
    })
    .await
    .context("EFI deployment task")?
}

fn run(
    efi_part: &str,
    release: &release::Config,
    install_profile: &Profile,
    luks_key: &[u8],
    tpm_available: bool,
    sb_hierarchy: Option<Bundle>,
) -> Result<(Vec<MeasuredSection>, Option<Bundle>)> {
    efi::mount(efi_part)?;
    let deployed = deploy(
        install_profile,
        release,
        luks_key,
        tpm_available,
        sb_hierarchy,
    );
    efi::unmount();

    deployed
}

fn deploy(
    install_profile: &Profile,
    release: &release::Config,
    luks_key: &[u8],
    tpm_available: bool,
    sb_hierarchy: Option<Bundle>,
) -> Result<(Vec<MeasuredSection>, Option<Bundle>)> {
    let esp_root = PathBuf::from(efi::MOUNT_POINT);
    let dest = efi::prepare(&esp_root, esp::arch::Arch::current().boot_path())?;

    let (metadata, sb_hierarchy) = AtomicFile::new(&dest, AllowOverwrite)
        .write(|uki_file| write_uki(uki_file, &esp_root, install_profile, release, sb_hierarchy))?;

    if !tpm_available {
        efi::write_bytes(Path::new(efi::MOUNT_POINT), "luks", luks_key)?;
    }

    Ok((metadata.sections, sb_hierarchy))
}

fn write_uki(
    uki_file: &mut File,
    esp_root: &Path,
    install_profile: &Profile,
    release: &release::Config,
    sb_hierarchy: Option<Bundle>,
) -> Result<(wizard::metadata::Metadata, Option<Bundle>)> {
    let (overlay_r, mut overlay_w) = if install_profile.overlay().is_some() {
        let (reader, writer) = UnixStream::pair()?;
        (Some(reader), Some(writer))
    } else {
        (None, None)
    };

    std::thread::scope(|scope| -> Result<_> {
        let demux = overlay_r
            .map(move |mut reader| scope.spawn(move || efi::extract_tar(esp_root, &mut reader)));

        let built = build(
            uki_file,
            install_profile,
            release,
            overlay_w.as_mut(),
            sb_hierarchy,
        );

        drop(overlay_w);

        if let Some(demux) = demux {
            demux
                .join()
                .map_err(|_error| anyhow::anyhow!("overlay extraction thread panicked"))??;
        }

        built
    })
}

fn build(
    uki_file: &mut File,
    install_profile: &Profile,
    release: &release::Config,
    overlay_w: Option<&mut UnixStream>,
    sb_hierarchy: Option<Bundle>,
) -> Result<(wizard::metadata::Metadata, Option<Bundle>)> {
    let pair = sb_hierarchy.as_ref().map(|hierarchy| SigningPair {
        signer: &hierarchy.db.signer,
        certificate: &hierarchy.db.certificate,
    });

    let mut request = Request::new(release.version.clone(), &release.registry)
        .artifact(Artifact::Uki, uki_file)?;
    if let Some(writer) = overlay_w {
        request = request.artifact(Artifact::Overlays, writer)?;
    }

    let request = match pair.as_ref() {
        Some(pair) => request.sign(pair),
        None => request,
    };

    let metadata = request
        .build(install_profile)
        .context("wizard install build")?;

    Ok((metadata, sb_hierarchy))
}
