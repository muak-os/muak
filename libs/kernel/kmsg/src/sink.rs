use rustix::fd::OwnedFd;

use super::{PIECES, open_sink, write_vectored};

// Linux ratelimits each open `/dev/kmsg` descriptor to a burst of 10 writes;
// writes past the budget are reported as successful while being dropped.
pub(super) const WRITE_BUDGET: usize = 10;

pub(super) struct Sink {
    pub(super) fd: Option<OwnedFd>,
    pub(super) writes: usize,
}

impl Sink {
    pub(super) fn open() -> Self {
        Self {
            fd: open_sink(),
            writes: 0,
        }
    }

    pub(super) fn write(&mut self, pieces: &[&[u8]; PIECES]) -> bool {
        if self.writes >= WRITE_BUDGET && !self.rotate() {
            return false;
        }

        let Some(fd) = self.fd.as_ref() else {
            return false;
        };

        if write_vectored(fd, pieces) {
            self.writes = self.writes.saturating_add(1);
            return true;
        }

        // The kernel ratelimits `/dev/kmsg` per open descriptor, so a cached
        // sink can start rejecting writes; retry once through a fresh open.
        let Some(fresh) = open_sink() else {
            return false;
        };

        if write_vectored(&fresh, pieces) {
            self.fd = Some(fresh);
            self.writes = 1;
            return true;
        }

        false
    }

    fn rotate(&mut self) -> bool {
        let Some(fresh) = open_sink() else {
            return false;
        };

        self.fd = Some(fresh);
        self.writes = 0;
        true
    }
}
