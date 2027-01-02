//! Scheduled system reboot transitions.

use core::time::Duration;

use rustix::system::RebootCommand;

/// Schedules a reboot after the given number of seconds.
pub(crate) fn reboot(delay: u64) {
    tokio::spawn(async move {
        kmsg::info!("System will reboot in {delay} seconds...");
        tokio::time::sleep(Duration::from_secs(delay)).await;

        kmsg::info!("reboot now...");
        drop(
            tokio::task::spawn_blocking(move || {
                rustix::fs::sync();
                let _result = rustix::system::reboot(RebootCommand::Restart);
            })
            .await,
        );
    });
}
