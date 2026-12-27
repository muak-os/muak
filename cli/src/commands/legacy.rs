use anyhow::Result;
use tonic::transport::Channel;
use tui::console::Console;

use crate::client::vm_service::vm_service_client::VmServiceClient;
use crate::commands::vm;
use crate::{Cli, Commands};

pub(super) async fn handle(cli: Cli, channel: Channel, console: &Console) -> Result<()> {
    match cli.command {
        Commands::Vm { action } => {
            let mut client = VmServiceClient::new(channel);

            vm::handle(&mut client, action, console).await
        }
        Commands::Auth { .. }
        | Commands::Config { .. }
        | Commands::Rollback { .. }
        | Commands::Security { .. }
        | Commands::Install { .. }
        | Commands::Update { .. }
        | Commands::Disks { .. }
        | Commands::Reset { .. }
        | Commands::Reboot
        | Commands::Shutdown { .. }
        | Commands::Version
        | Commands::Service { .. }
        | Commands::Dmesg { .. }
        | Commands::Logs { .. }
        | Commands::Context { .. } => anyhow::bail!("Command not handled"),
    }
}
