//! Build subcommand.

use core::fmt::Write as _;
use core::time::Duration;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use koci::arch::Arch;
use sbolt::keys::{SigningPair, load_certificate_from_pem, load_signer_from_pem};
use sha2::{Digest as _, Sha256};
use tui::console::Console;
use tui::live::summary::Summary;
use tui::progress::sink::Sink;
use tui::{progress, units};
use wizard::artifact::Artifact;
use wizard::codec::Codec;
use wizard::config;
use wizard::domain::profile::Profile;
use wizard::domain::resolution::BuildIdentity;
use wizard::request::Request;

use super::progress as cli_progress;
use super::tracked::ArtifactTracker;

type ArtifactSink<'a> = Sink<File, ArtifactTracker<'a>>;

/// Arguments of the `build` subcommand.
#[derive(Debug, clap::Args)]
pub(super) struct Args {
    #[arg(short, long)]
    profile: PathBuf,

    #[arg(long, num_args(1..), value_parser = parse_artifact)]
    artifacts: Vec<Artifact>,

    #[arg(long)]
    version: String,

    #[arg(long)]
    registry: String,

    #[arg(long, value_parser = wizard::arch::parse)]
    arch: Arch,

    #[arg(long, value_parser = Codec::parse)]
    compression: Option<Codec>,

    #[arg(short, long, default_value = ".")]
    output_dir: PathBuf,

    #[arg(long, requires = "signing_cert")]
    signing_key: Option<PathBuf>,

    #[arg(long, requires = "signing_key")]
    signing_cert: Option<PathBuf>,
}

/// Executes the `build` subcommand.
pub(super) fn run(args: &Args, console: &Console) -> Result<()> {
    if args.artifacts.is_empty() {
        bail!("at least one artifact must be specified");
    }

    let cache_dir = std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache/muak/koci"));
    if let Some(dir) = cache_dir {
        config::init_cache(dir);
    }

    let profile = Profile::read(&args.profile)?;

    let owned_pair = match (args.signing_key.as_ref(), args.signing_cert.as_ref()) {
        (Some(key_path), Some(cert_path)) => Some((
            load_signer_from_pem(key_path)?,
            load_certificate_from_pem(cert_path)?,
        )),
        _ => None,
    };
    let signing = owned_pair.as_ref().map(|pair| SigningPair {
        signer: &pair.0,
        certificate: &pair.1,
    });

    let codec = args.compression.unwrap_or_default();
    let started = Instant::now();

    let metadata = cli_progress::tracked(console, |reporter| {
        let mut files: Vec<(Artifact, ArtifactSink<'_>)> = Vec::new();
        for &artifact in &args.artifacts {
            let output_path = args.output_dir.join(artifact.output_name(codec));
            let file = File::create(&output_path)
                .with_context(|| format!("create output file {}", output_path.display()))?;
            let tracker = ArtifactTracker::new(artifact, reporter);
            files.push((artifact, Sink::new(file, tracker, 0)));
        }

        let mut request = Request::new(&args.version, &args.registry)
            .arch(args.arch)
            .progress(reporter);
        if let Some(compression) = args.compression {
            request = request.codec(compression);
        }
        for pair in &mut files {
            let writer: &mut (dyn std::io::Write + Send) = &mut pair.1;
            request = request.artifact(pair.0, writer)?;
        }

        let request = match signing {
            Some(ref pair) => request.sign(pair),
            None => request,
        };

        request.build(&profile).context("build artifacts")
    })?;

    report_outputs(
        args,
        codec,
        started.elapsed(),
        console,
        metadata.identity.as_ref(),
    );

    Ok(())
}

fn parse_artifact(input: &str) -> Result<Artifact> {
    match input {
        "kernel" => Ok(Artifact::Kernel),
        "initramfs" => Ok(Artifact::Initramfs),
        "cmdline" => Ok(Artifact::Cmdline),
        "uki" => Ok(Artifact::Uki),
        "iso" => Ok(Artifact::Iso),
        "raw" => Ok(Artifact::Raw),
        "overlays" => Ok(Artifact::Overlays),
        _ => Err(anyhow::anyhow!("unknown artifact: {input}")),
    }
}

fn report_outputs(
    args: &Args,
    codec: Codec,
    elapsed: Duration,
    console: &Console,
    identity: Option<&BuildIdentity>,
) {
    let title = format!(
        "Built {} artifacts in {}",
        args.artifacts.len(),
        elapsed_text(elapsed)
    );
    let multiple = args.artifacts.len() > 1;
    let mut rows: Vec<(String, String)> = Vec::new();
    for &artifact in &args.artifacts {
        let path = args.output_dir.join(artifact.output_name(codec));
        let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        rows.push((
            artifact.filename().to_owned(),
            format!("{} ({})", path.display(), units::bytes(size)),
        ));
        let label = if multiple {
            format!("sha256 {}", artifact.filename())
        } else {
            "sha256".to_owned()
        };
        let digest = digest(&path).unwrap_or_else(|_error| "unavailable".to_owned());
        rows.push((label, digest));
    }
    if let Some(identity) = identity {
        rows.push(("resolution".to_owned(), identity.resolution().to_string()));
        rows.push(("profile".to_owned(), identity.profile().to_string()));
        rows.push(("release".to_owned(), identity.release().to_owned()));
        rows.push(("catalog".to_owned(), identity.catalog().pinned()));
    }
    let borrowed: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.0.as_str(), row.1.as_str()))
        .collect();

    console.report(&Summary::new(&title, &borrowed));
}

fn elapsed_text(elapsed: Duration) -> String {
    if elapsed < Duration::from_secs(1) {
        format!("{}ms", elapsed.as_millis())
    } else {
        progress::clock(elapsed)
    }
}

fn digest(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        let Some(chunk) = buffer.get(..read) else {
            break;
        };
        if chunk.is_empty() {
            break;
        }
        hasher.update(chunk);
    }

    let mut value = String::with_capacity(71);
    value.push_str("sha256:");
    for byte in hasher.finalize() {
        if write!(&mut value, "{byte:02x}").is_err() {
            bail!("format artifact digest");
        }
    }

    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_text_renders_sub_second_durations_in_milliseconds() {
        // ARRANGE
        let zero = Duration::ZERO;
        let sub_second = Duration::from_millis(999);

        // ACT
        let zero_text = elapsed_text(zero);
        let sub_second_text = elapsed_text(sub_second);

        // ASSERT
        assert_eq!(zero_text, "0ms");
        assert_eq!(sub_second_text, "999ms");
    }

    #[test]
    fn elapsed_text_renders_whole_seconds_in_clock_format() {
        // ARRANGE
        let one_second = Duration::from_secs(1);

        // ACT
        let text = elapsed_text(one_second);

        // ASSERT
        assert_eq!(text, "00:01");
    }

    #[test]
    fn elapsed_text_renders_multi_minute_and_hour_clock_format() {
        // ARRANGE
        let long = Duration::from_secs(3723);

        // ACT
        let text = elapsed_text(long);

        // ASSERT
        assert_eq!(text, "1:02:03");
    }
}
