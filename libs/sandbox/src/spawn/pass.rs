//! Preserves passed descriptor sources that collide with installation targets.

use std::os::fd::{AsRawFd as _, BorrowedFd, OwnedFd, RawFd};

use crate::error::{Result, SandboxError};
use crate::sys::linux::spawn;

#[derive(Clone, Copy)]
pub(crate) struct Entry {
    pub(crate) source: RawFd,
    pub(crate) target: RawFd,
}

pub(crate) struct Prepared {
    entries: Vec<Entry>,
    _duplicates: Vec<OwnedFd>,
}

impl Prepared {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }
}

pub(crate) fn prepare(pass: &[(BorrowedFd<'_>, RawFd)], files: [RawFd; 3]) -> Result<Prepared> {
    let floor = floor(pass);
    let mut entries = Vec::with_capacity(pass.len());
    let mut duplicates = Vec::new();
    for &(fd, target) in pass {
        let source = fd.as_raw_fd();
        if collides(source, pass, files) {
            let duplicate = spawn::duplicate_above(fd, floor).map_err(SandboxError::Io)?;
            let scratch = duplicate.as_raw_fd();
            duplicates.push(duplicate);
            entries.push(Entry {
                source: scratch,
                target,
            });
        } else {
            entries.push(Entry { source, target });
        }
    }

    Ok(Prepared {
        entries,
        _duplicates: duplicates,
    })
}

fn collides(source: RawFd, pass: &[(BorrowedFd<'_>, RawFd)], files: [RawFd; 3]) -> bool {
    let pass_target = pass.iter().any(|&(_, target)| target == source);
    let stdio_target = files
        .into_iter()
        .zip([0_i32, 1_i32, 2_i32])
        .any(|(file, target)| file >= 0_i32 && target == source);

    pass_target || stdio_target
}

fn floor(pass: &[(BorrowedFd<'_>, RawFd)]) -> RawFd {
    pass.iter()
        .fold(2_i32, |highest, &(source, target)| {
            highest.max(source.as_raw_fd()).max(target)
        })
        .saturating_add(1)
}
