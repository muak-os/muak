//! Extract the files of an OCI image.

use core::time::Duration;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use koci::progress::Reporter;
use koci::pull;
use koci::signature::Verification;
use oci::arch;
use oci::arch::Arch;
use tui::live::summary::Summary;

use super::{Console, parse_arch, progress, read_key_file};

/// Arguments of the `pull` subcommand.
#[derive(clap::Args, Debug)]
pub(super) struct Args {
    #[arg(short, long)]
    image: String,

    #[arg(long, value_parser = parse_arch)]
    arch: Option<Arch>,

    #[arg(short, long)]
    output: PathBuf,

    #[arg(long)]
    offline: bool,

    #[arg(long, value_name = "PATH", requires = "sig_annotation")]
    pub_key: Option<PathBuf>,

    #[arg(long, value_name = "KEY", requires = "pub_key")]
    sig_annotation: Option<String>,
}

/// Execute the `pull` subcommand.
pub(crate) fn run(args: Args, console: &Console) -> Result<()> {
    let Args {
        image,
        arch,
        output,
        offline,
        pub_key,
        sig_annotation,
    } = args;

    let pubkey_pem = pub_key
        .as_ref()
        .map(|path| read_key_file(path))
        .transpose()?;

    let verification =
        pubkey_pem
            .as_deref()
            .zip(sig_annotation.as_deref())
            .map(|(pubkey_pem, sig_annotation)| Verification {
                pubkey_pem,
                sig_annotation,
            });

    let target_arch = arch.unwrap_or(arch::host());
    let strategy = if offline {
        pull::Strategy::CacheOnly
    } else {
        pull::Strategy::Network
    };

    if verification.is_none() {
        console.warn(
            "No public key provided - manifest signature verification is DISABLED. \
             This image has not been authenticated and may have been tampered with.",
        )?;
    }

    let started = Instant::now();
    let resolution = progress::tracked(console, "pull image", |reporter| {
        extract(
            &output,
            &image,
            target_arch,
            verification.as_ref(),
            strategy,
            reporter,
        )
    })?;

    print_summary(&resolution, &output, started.elapsed(), console);

    Ok(())
}

fn extract(
    output: &Path,
    image: &str,
    arch: Arch,
    verification: Option<&Verification<'_>>,
    strategy: pull::Strategy,
    reporter: &dyn Reporter,
) -> koci::error::Result<pull::Resolution> {
    let mut tree = pull::extract::Tree::new(output);
    let resolution = pull::files(image, &arch, verification, strategy, reporter, |entry| {
        tree.write(entry)
    })?;
    tree.finish()?;

    Ok(resolution)
}

fn print_summary(
    resolution: &pull::Resolution,
    output: &Path,
    elapsed: Duration,
    console: &Console,
) {
    let layers = resolution.layers;
    let title = format!("Pulled {layers} layers in {}", format_elapsed(elapsed));
    let output_text = output.display().to_string();
    let rows = [
        ("Digest", resolution.digest.as_str()),
        ("Output", output_text.as_str()),
    ];
    console.report(&Summary::new(&title, &rows));
}

fn format_elapsed(elapsed: Duration) -> String {
    let tenths = elapsed.as_millis().checked_div(100).unwrap_or(0);
    let whole = tenths.checked_div(10).unwrap_or(0);
    let fraction = tenths.checked_rem(10).unwrap_or(0);

    format!("{whole}.{fraction}s")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use clap::Parser as _;
    use oci::arch::Arch;

    use crate::cli::{Args as CliArgs, Command};

    #[test]
    fn pull_subcommand_parses_optional_arch_and_pubkey() {
        // ARRANGE
        let args = CliArgs::try_parse_from([
            "koci",
            "pull",
            "--image",
            "repo:test",
            "--arch",
            "arm64",
            "--output",
            "out",
            "--pub-key",
            "koci.pub",
            "--sig-annotation",
            "dev.muak.sig",
        ])
        .expect("parse pull args");

        // ACT
        let Command::Pull(pulled) = args.command else {
            panic!("expected pull command");
        };

        // ASSERT
        assert_eq!(pulled.image, "repo:test");
        assert!(matches!(pulled.arch, Some(Arch::Arm64)));
        assert_eq!(pulled.output, Path::new("out"));
        assert_eq!(pulled.pub_key.as_deref(), Some(Path::new("koci.pub")));
        assert_eq!(pulled.sig_annotation.as_deref(), Some("dev.muak.sig"));
    }

    #[test]
    fn pull_parses_the_offline_flag() {
        // ARRANGE
        let args = CliArgs::try_parse_from([
            "koci",
            "pull",
            "--image",
            "repo:test",
            "--output",
            "out",
            "--offline",
        ])
        .expect("parse pull args");

        // ACT
        let Command::Pull(pulled) = args.command else {
            panic!("expected pull command");
        };

        // ASSERT
        assert!(pulled.offline);
    }

    #[test]
    fn pull_requires_sig_annotation_alongside_pub_key() {
        // ARRANGE / ACT
        let error = CliArgs::try_parse_from([
            "koci",
            "pull",
            "--image",
            "repo:test",
            "--output",
            "out",
            "--pub-key",
            "koci.pub",
        ])
        .expect_err("pull without sig annotation should not parse");

        // ASSERT
        assert!(error.to_string().contains("--sig-annotation"));
    }
}
