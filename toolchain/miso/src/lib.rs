//! Miso - Packages a Unified Kernel Image into a bootable image.

#![warn(missing_docs)]

pub mod error;
pub mod iso;
pub mod raw;

/// FAT volume label written to every ESP this crate builds.
pub(crate) const ESP_VOLUME_LABEL: esp::VolumeLabel = esp::VolumeLabel::new(*b"MUAKOS     ");
