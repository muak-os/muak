//! VM actor handle and task entry points.

mod commands;
mod state;
mod tap;

use core::fmt::{Display, Formatter, Result as FmtResult};
use std::io::Error as IoError;
use std::path::{Path, PathBuf};

use anyhow::Error as AnyhowError;
use api::vm::{Config, Info};
use btrfs::error::BtrfsError;
pub(crate) use commands::VmCommand;
use net_runtime_tokio::Tokio;
use state::VmActor;
use tokio::sync::mpsc::error::SendError;
use tokio::sync::oneshot::error::RecvError;
use tokio::sync::{mpsc, oneshot};

/// Internal failure kinds returned by the VM actor.
#[derive(Debug)]
pub(crate) enum Error {
    /// The requested VM does not exist.
    NotFound(String),
    /// The requested lifecycle transition conflicts with the VM state.
    Conflict(String),
    /// A lifecycle precondition is not satisfied.
    Precondition(String),
    /// An unexpected backend operation failed.
    Internal(AnyhowError),
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match *self {
            Self::NotFound(ref message)
            | Self::Conflict(ref message)
            | Self::Precondition(ref message) => f.write_str(message),
            Self::Internal(ref error) => write!(f, "{error:#}"),
        }
    }
}

impl From<AnyhowError> for Error {
    fn from(error: AnyhowError) -> Self {
        Self::Internal(error)
    }
}

impl From<IoError> for Error {
    fn from(error: IoError) -> Self {
        Self::Internal(error.into())
    }
}

impl From<RecvError> for Error {
    fn from(error: RecvError) -> Self {
        Self::Internal(error.into())
    }
}

impl From<SendError<VmCommand>> for Error {
    fn from(error: SendError<VmCommand>) -> Self {
        Self::Internal(error.into())
    }
}

impl From<BtrfsError> for Error {
    fn from(error: BtrfsError) -> Self {
        Self::Internal(error.into())
    }
}

impl Error {
    pub(crate) fn not_found(vm_id: &str) -> Self {
        Self::NotFound(format!("VM not found: {vm_id}"))
    }

    pub(crate) fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }

    pub(crate) fn precondition(message: impl Into<String>) -> Self {
        Self::Precondition(message.into())
    }
}

#[derive(Clone)]
pub(crate) struct VmHandle {
    tx: mpsc::Sender<VmCommand>,
    workload_dir: PathBuf,
}

impl VmHandle {
    pub(crate) const fn new(tx: mpsc::Sender<VmCommand>, workload_dir: PathBuf) -> Self {
        Self { tx, workload_dir }
    }

    pub(crate) fn workload_dir(&self) -> &Path {
        &self.workload_dir
    }

    pub(crate) async fn create(&self, config: Config) -> Result<String, Error> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(VmCommand::Create { config, reply }).await?;

        rx.await?
    }

    pub(crate) async fn start(&self, vm_id: String) -> Result<(), Error> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(VmCommand::Start { vm_id, reply }).await?;

        rx.await?
    }

    pub(crate) async fn stop(&self, vm_id: String, force: bool) -> Result<(), Error> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(VmCommand::Stop {
                vm_id,
                force,
                reply,
            })
            .await?;

        rx.await?
    }

    pub(crate) async fn delete(&self, vm_id: String) -> Result<(), Error> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(VmCommand::Delete { vm_id, reply }).await?;

        rx.await?
    }

    pub(crate) async fn get(&self, vm_id: String) -> Result<Info, Error> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(VmCommand::Get { vm_id, reply }).await?;

        rx.await?
    }

    pub(crate) async fn list(&self) -> Result<Vec<Info>, Error> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(VmCommand::List { reply }).await?;

        rx.await?
    }

    pub(crate) async fn upload_file(
        &self,
        filename: &str,
        data: Vec<u8>,
        vm_id: &str,
    ) -> Result<String, Error> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(VmCommand::UploadFile {
                filename: filename.to_owned(),
                data,
                vm_id: vm_id.to_owned(),
                reply,
            })
            .await?;

        rx.await?
    }

    pub(crate) async fn get_serial_log(
        &self,
        vm_id: String,
        tail_lines: i64,
    ) -> Result<String, Error> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(VmCommand::GetSerialLog {
                vm_id,
                tail_lines,
                reply,
            })
            .await?;

        rx.await?
    }
}

pub(crate) fn start_vm(
    runtime: Tokio,
    bridge_name: String,
    kvm_available: bool,
    auto_restart: bool,
    workload_dir: PathBuf,
) -> VmHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel(32);
    let handle = VmHandle::new(cmd_tx, workload_dir.clone());

    tokio::spawn(async move {
        let mut actor = VmActor::new(
            runtime,
            bridge_name,
            kvm_available,
            auto_restart,
            workload_dir,
        );
        actor.run(cmd_rx).await;
    });

    handle
}
