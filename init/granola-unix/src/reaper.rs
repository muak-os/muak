//! Child process reaping for supervised services.

use std::collections::HashMap;

use rustix::process::{self, Pid, WaitOptions, WaitStatus};
use tokio::signal::unix::{self, Signal, SignalKind};

/// Exit information for a reaped child process.
pub(crate) struct ChildExit {
    pub(crate) pid: i32,
    pub(crate) exit_code: Option<i32>,
    pub(crate) signal: Option<i32>,
}

/// PID 1 child reaper using SIGCHLD and `waitpid(-1, WNOHANG)`.
pub(crate) struct Reaper {
    sigchld: Signal,
    known_pids: HashMap<i32, String>,
}

impl Reaper {
    /// Creates a reaper listening for child termination signals.
    pub(crate) fn new() -> anyhow::Result<Self> {
        let sigchld = unix::signal(SignalKind::child())?;
        Ok(Self {
            sigchld,
            known_pids: HashMap::new(),
        })
    }

    /// Registers a PID as belonging to a named supervised service.
    pub(crate) fn track(&mut self, pid: i32, name: String) {
        self.known_pids.insert(pid, name);
    }

    /// Waits for the next batch of child exits (may block).
    pub(crate) async fn wait_for_exits(&mut self) -> Vec<(String, ChildExit)> {
        self.sigchld.recv().await;
        self.reap_all()
    }

    /// Non-blocking drain of all already-terminated children.
    pub(crate) fn reap_all(&mut self) -> Vec<(String, ChildExit)> {
        let mut service_exits = Vec::new();
        let Some(any_child) = Pid::from_raw(-1) else {
            return service_exits;
        };

        while let Ok(Some((child, status))) = process::waitpid(Some(any_child), WaitOptions::NOHANG)
        {
            self.reap_child(&mut service_exits, child, status);
        }

        service_exits
    }

    // Forwards a child exit to the supervisor when its PID is known.
    fn dispatch_exit(
        &mut self,
        service_exits: &mut Vec<(String, ChildExit)>,
        pid: i32,
        exit: ChildExit,
    ) {
        if let Some(name) = self.known_pids.remove(&pid) {
            service_exits.push((name, exit));
        } else {
            kmsg::debug!(
                "Reaped orphan process PID {} (exit_code={:?}, signal={:?})",
                pid,
                exit.exit_code,
                exit.signal
            );
        }
    }

    // Decodes one terminated child and forwards it when it exited.
    fn reap_child(
        &mut self,
        service_exits: &mut Vec<(String, ChildExit)>,
        child: Pid,
        status: WaitStatus,
    ) {
        let pid = child.as_raw_nonzero().get();
        let Some(exit) = decode_wait_status(pid, status) else {
            return;
        };
        self.dispatch_exit(service_exits, pid, exit);
    }
}

fn decode_wait_status(pid: i32, status: WaitStatus) -> Option<ChildExit> {
    if status.exited() {
        Some(ChildExit {
            pid,
            exit_code: status.exit_status(),
            signal: None,
        })
    } else if status.signaled() {
        Some(ChildExit {
            pid,
            exit_code: None,
            signal: status.terminating_signal(),
        })
    } else {
        None
    }
}
