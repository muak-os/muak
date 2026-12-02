mod common;

use core::time::Duration;

use anyhow::{Context as _, Result, ensure};
use common::{boot_and_install, system_disk};
use e2e::artifacts::Artifacts;
use e2e::cli::Cli;
use e2e::vm::TestFixture;
use e2e::{assert_success, assert_success_insecure};
use tempfile::NamedTempFile;
use tokio::time::timeout;

#[cfg(test)]
#[expect(
    clippy::excessive_nesting,
    reason = "closures inside boot_and_install calls"
)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn install() -> Result<()> {
        // ARRANGE
        let artifacts = Artifacts::from_env()?;
        let (fixture, cli) = boot_and_install(&artifacts, |cfg| {
            cfg.host.secureboot = false;
        })
        .await?;

        // ACT
        let disks = assert_success!(cli, ["disks"]).await?;

        // ASSERT
        ensure!(
            disks.contains("nvme0n1"),
            "expected nvme0n1 in disk listing, got: {disks}"
        );
        fixture
            .vm
            .assert_serial_contains("[millefeuille] Persistent partitions mounted")?;
        Ok(())
    }

    #[tokio::test]
    async fn install_secureboot() -> Result<()> {
        // ARRANGE
        let artifacts = Artifacts::from_env()?;
        let (fixture, cli) = boot_and_install(&artifacts, |_| {}).await?;

        // ACT
        let security = assert_success!(cli, ["security", "state"]).await?;

        // ASSERT
        ensure!(
            security.contains("Secure Boot: Enabled"),
            "expected Secure Boot to be enabled, got: {security}"
        );
        fixture
            .vm
            .assert_serial_contains("[millefeuille] Persistent partitions mounted")?;
        Ok(())
    }

    #[tokio::test]
    async fn install_with_online_generated_config() -> Result<()> {
        // ARRANGE
        let artifacts = Artifacts::from_env()?;
        let fixture = TestFixture::boot_install(&artifacts)?;
        fixture.vm.wait_ready(Duration::from_mins(1)).await?;
        let cli = Cli::new(&artifacts.cli_bin, fixture.vm.host_port)?;

        // ACT
        let raw = cli
            .assert_success_impl(["config", "generate"], true)
            .await?;
        let mut cfg: config::system::Config = config::system::parse_from_str(&raw)
            .context("online generate must emit a valid config")?;

        // ASSERT
        ensure!(
            cfg.release.version == common::install_version(),
            "expected version {} prefilled, got: {}",
            common::install_version(),
            cfg.release.version
        );
        ensure!(
            cfg.host.extensions.is_empty(),
            "expected no extensions prefilled, got: {:?}",
            cfg.host.extensions
        );

        cfg.disk = system_disk();
        cfg.release.registry = common::install_registry();
        let patched = config::system::serialize(&cfg).context("serialise generated config")?;
        let config_file = NamedTempFile::new().context("create config tempfile")?;
        std::fs::write(config_file.path(), patched).context("write config tempfile")?;

        timeout(
            Duration::from_mins(1),
            assert_success_insecure!(
                cli,
                [
                    "install",
                    "--config",
                    &config_file.path().display().to_string(),
                ]
            ),
        )
        .await
        .map_err(|_elapsed| anyhow::anyhow!("install timed out after 1 minute"))??;

        fixture
            .vm
            .assert_serial_contains("[millefeuille] Persistent partitions mounted")?;
        Ok(())
    }

    #[tokio::test]
    async fn disks_list_reports_identity_columns() -> Result<()> {
        // ARRANGE
        let artifacts = Artifacts::from_env()?;
        let fixture = TestFixture::boot_install(&artifacts)?;
        fixture.vm.wait_ready(Duration::from_mins(1)).await?;
        let cli = Cli::new(&artifacts.cli_bin, fixture.vm.host_port)?;

        // ACT
        let output = assert_success_insecure!(cli, ["disks", "--wide"]).await?;

        // ASSERT
        ensure!(
            output.contains("nvme0n1"),
            "expected nvme0n1 in disk list, got: {output}"
        );
        ensure!(
            output.contains("SERIAL") && output.contains("WWID"),
            "expected SERIAL and WWID columns, got: {output}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn disks_show_details_single_disk() -> Result<()> {
        // ARRANGE
        let artifacts = Artifacts::from_env()?;
        let fixture = TestFixture::boot_install(&artifacts)?;
        fixture.vm.wait_ready(Duration::from_mins(1)).await?;
        let cli = Cli::new(&artifacts.cli_bin, fixture.vm.host_port)?;

        // ACT
        let output = assert_success_insecure!(cli, ["disks", "show", "nvme0n1"]).await?;

        // ASSERT
        ensure!(
            output.contains("nvme0n1"),
            "expected nvme0n1 in show output, got: {output}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn install_dry_run_prints_resolved_plan() -> Result<()> {
        // ARRANGE
        let artifacts = Artifacts::from_env()?;
        let fixture = TestFixture::boot_install(&artifacts)?;
        fixture.vm.wait_ready(Duration::from_mins(1)).await?;
        let cli = Cli::new(&artifacts.cli_bin, fixture.vm.host_port)?;

        let (registry, version) = (common::install_registry(), common::install_version());
        let config_file = cli
            .generate_config(|cfg| {
                cfg.disk = system_disk();
                cfg.release.registry = registry;
                cfg.release.version = version;
                cfg.host.secureboot = false;
            })
            .await?;

        // ACT
        let output = assert_success_insecure!(
            cli,
            [
                "install",
                "--config",
                &config_file.path().display().to_string(),
                "--dry-run",
            ]
        )
        .await?;

        // ASSERT
        ensure!(
            output.contains("ROLE") && output.contains("DEVICE"),
            "expected the disk table header, got: {output}"
        );
        ensure!(
            output
                .lines()
                .any(|line| line.contains("system") && line.contains("/dev/nvme0n1")),
            "expected the resolved system disk row, got: {output}"
        );
        ensure!(
            output.contains("Dry run: nothing was written"),
            "expected the dry-run message in output, got: {output}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn disks_wipe_previews_and_wipes_blank_disk() -> Result<()> {
        // ARRANGE
        let artifacts = Artifacts::from_env()?;
        let fixture = TestFixture::boot_install(&artifacts)?;
        fixture.vm.wait_ready(Duration::from_mins(1)).await?;
        let cli = Cli::new(&artifacts.cli_bin, fixture.vm.host_port)?;
        let config_file = cli
            .generate_config(|cfg| {
                cfg.disk = system_disk();
                cfg.release.registry = common::install_registry();
                cfg.release.version = common::install_version();
                cfg.host.secureboot = false;
            })
            .await?;

        // ACT
        let preview =
            assert_success_insecure!(cli, ["disks", "wipe", "nvme0n1", "--dry-run"]).await?;
        let wiped = assert_success_insecure!(cli, ["disks", "wipe", "nvme0n1", "--yes"]).await?;
        let plan = assert_success_insecure!(
            cli,
            [
                "install",
                "--config",
                &config_file.path().display().to_string(),
                "--dry-run",
            ]
        )
        .await?;

        // ASSERT
        ensure!(
            preview.contains("Would wipe /dev/nvme0n1"),
            "expected a wipe preview, got: {preview}"
        );
        ensure!(
            preview.contains("read_only") && preview.contains("system_disk_in_use"),
            "expected the resolved wipe checks in the preview, got: {preview}"
        );
        ensure!(
            wiped.contains("Wiped /dev/nvme0n1"),
            "expected the wipe summary, got: {wiped}"
        );
        ensure!(
            plan.contains("Dry run: nothing was written"),
            "expected the wiped disk to preflight clean, got: {plan}"
        );
        Ok(())
    }
}
