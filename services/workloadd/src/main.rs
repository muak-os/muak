//! Workload daemon for Muak - Manages virtual machines and their life cycle.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "service output is captured per service by PID 1; the logging facade is pending"
)]

mod actor;
mod disk;
mod hypervisor;
mod ipc;
mod persistence;

use std::path::PathBuf;

use actor::start_vm;
use anyhow::{Context as _, Result};
use config::system::network::InterfaceKind;
use granola_service::notify::Health;
use granola_service::{signal, socket};
use rustix::process::{WaitOptions, wait};
use tokio::fs::create_dir_all;
use tokio::signal::unix::{SignalKind, signal as unix_signal};

#[granola_service::service("workloadd")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    config::init()?;
    set_child_subreaper()?;

    notifier.status("Initializing workload daemon", Health::Healthy)?;

    let kvm_available = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok();
    if !kvm_available {
        kmsg::warn!(@ "workloadd", "/dev/kvm is not available, entering degraded mode");
        notifier.status("KVM not available", Health::Degraded)?;
    }

    create_dir_all(persistence::VMS_DIR).await?;

    let runtime = net_runtime_tokio::Tokio::new()?;

    let bridge_name = config::system::network()
        .context("Failed to load network configuration")?
        .interfaces
        .iter()
        .find(|i| i.kind == InterfaceKind::Bridge)
        .map(|i| i.name.to_string())
        .context("no bridge interface found in network config")?;

    let auto_restart = config::system::vm()
        .context("Failed to load VM configuration")?
        .auto_restart;

    let vm_handle = start_vm(
        runtime,
        bridge_name,
        kvm_available,
        auto_restart,
        PathBuf::from(disk::WORKLOAD_DIR),
    )
    .await;

    let listener = socket::listener()?;

    notifier.ready()?;

    let request_handle = vm_handle.clone();
    let server = api_http::server::serve_unix(
        listener,
        move |request: hyper::Request<hyper::body::Incoming>| {
            let handle = request_handle.clone();

            async move { ipc::handle_request(&handle, request).await }
        },
        signal::shutdown(),
        |message| kmsg::error!("{message}"),
    );

    let mut sigchld = unix_signal(SignalKind::child())?;

    let sigchld_handle = tokio::spawn(async move {
        while sigchld.recv().await.is_some() {
            reap_children();
        }
    });

    let scrub_handle = tokio::spawn(disk::scrub::timer());

    if let Err(e) = server.await {
        kmsg::error!("Server error: {}", e.message());

        return Err(e.into());
    }

    disk::scrub::shutdown();
    sigchld_handle.abort();
    scrub_handle.abort();

    Ok(())
}

fn set_child_subreaper() -> Result<()> {
    rustix::process::set_child_subreaper(None)
        .map_err(|e| anyhow::anyhow!("Failed to set child subreaper: {e}"))?;
    println!("Set as child subreaper");

    Ok(())
}

fn reap_children() {
    loop {
        match wait(WaitOptions::NOHANG) {
            Ok(Some((pid, status))) if status.exited() => {
                let exit_status = status.exit_status().unwrap_or(0_i32);
                println!(
                    "Child {} exited with status {}",
                    pid.as_raw_nonzero(),
                    exit_status
                );
            }
            Ok(Some((pid, status))) if status.signaled() => {
                let signal = status.terminating_signal().unwrap_or(0_i32);
                println!("Child {} killed by signal {}", pid.as_raw_nonzero(), signal);
            }
            Ok(None) | Err(_) => break,
            Ok(Some(_)) => {}
        }
    }
}
