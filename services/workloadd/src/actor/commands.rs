use api::vm::{Config, Info};
use tokio::sync::oneshot;

use super::Error;

pub(crate) enum VmCommand {
    Create {
        config: Config,
        reply: oneshot::Sender<Result<String, Error>>,
    },
    Start {
        vm_id: String,
        reply: oneshot::Sender<Result<(), Error>>,
    },
    Stop {
        vm_id: String,
        force: bool,
        reply: oneshot::Sender<Result<(), Error>>,
    },
    Delete {
        vm_id: String,
        reply: oneshot::Sender<Result<(), Error>>,
    },
    Get {
        vm_id: String,
        reply: oneshot::Sender<Result<Info, Error>>,
    },
    List {
        reply: oneshot::Sender<Result<Vec<Info>, Error>>,
    },
    UploadFile {
        filename: String,
        data: Vec<u8>,
        vm_id: String,
        reply: oneshot::Sender<Result<String, Error>>,
    },
    GetSerialLog {
        vm_id: String,
        tail_lines: i64,
        reply: oneshot::Sender<Result<String, Error>>,
    },
}
