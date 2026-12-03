//! Signature database parsing state machine.

use super::{DATA_HEADER_OFFSET, HEADER_OFFSET, HEADER_SIZE, Matcher, X509_GUID};

// Parser state of a [`Matcher`].
#[derive(Clone, Copy)]
pub(super) enum Phase {
    // Collecting a signature list header.
    Header,
    // Inside an X.509 list, matching one signature at a time.
    X509(Signature),
    // Skipping a list whose signature type is not X.509.
    Skip { end: u64 },
    // Skipping the rest of the database after an unparseable header.
    Done,
}

// Position inside the X.509 list of a [`Matcher`].
#[derive(Clone, Copy)]
pub(super) struct Signature {
    end: u64,
    start: u64,
    size: u64,
    position: usize,
    failed: bool,
}

impl Signature {
    const fn open(list_end: u64, start: u64, size: u64) -> Self {
        Self {
            end: list_end,
            start,
            size,
            position: 0,
            failed: false,
        }
    }

    const fn data_start(&self) -> u64 {
        self.start.saturating_add(DATA_HEADER_OFFSET)
    }

    const fn data_len(&self) -> u64 {
        self.size.saturating_sub(DATA_HEADER_OFFSET)
    }

    // Rolls onto the next signature of the list once `offset` left this one.
    const fn advance(self, offset: u64) -> Self {
        if offset < self.start.saturating_add(self.size) {
            return self;
        }

        Self {
            start: self.start.saturating_add(self.size),
            position: 0,
            failed: false,
            ..self
        }
    }
}

impl Matcher<'_> {
    pub(super) fn step(&mut self, byte: u8) {
        while !self.finished() && !self.consume(byte) {}
    }

    fn consume(&mut self, byte: u8) -> bool {
        match self.phase {
            Phase::Header => self.push_header(byte),
            Phase::X509(_signature) => self.push_x509(byte),
            Phase::Skip { .. } => self.push_skip(),
            Phase::Done => true,
        }
    }

    fn push_header(&mut self, byte: u8) -> bool {
        if let Some(slot) = self.header.get_mut(self.filled) {
            *slot = byte;
        }
        self.filled = self.filled.saturating_add(1);
        self.offset = self.offset.saturating_add(1);

        if self.filled == HEADER_SIZE {
            self.open_list();
        }

        true
    }

    // Consumes one byte of an X.509 list, or asks for it again once the list ends.
    fn push_x509(&mut self, byte: u8) -> bool {
        let Phase::X509(signature) = self.phase else {
            return true;
        };

        if self.offset >= signature.end {
            self.finish_list();

            return false;
        }

        let signature = self.match_byte(byte, signature.advance(self.offset));
        self.phase = Phase::X509(signature);
        self.offset = self.offset.saturating_add(1);

        if self.offset >= signature.end {
            self.finish_list();
        }

        true
    }

    const fn push_skip(&mut self) -> bool {
        let Phase::Skip { end } = self.phase else {
            return true;
        };

        if self.offset >= end {
            self.finish_list();

            return false;
        }

        self.offset = self.offset.saturating_add(1);

        true
    }

    fn open_list(&mut self) {
        self.list_match = false;

        let Some(start) = self.offset.checked_sub(HEADER_OFFSET) else {
            self.phase = Phase::Done;

            return;
        };

        let list_size = u64::from(u32_at(&self.header, 16));
        let header_size = u64::from(u32_at(&self.header, 20));
        let sig_size = u64::from(u32_at(&self.header, 24));
        let end = start.saturating_add(list_size);

        if list_size < HEADER_OFFSET {
            self.phase = Phase::Done;

            return;
        }

        let is_x509 = self.header.get(..16) == Some(X509_GUID.to_bytes().as_slice());
        self.phase = if is_x509 && sig_size >= DATA_HEADER_OFFSET {
            Phase::X509(Signature::open(
                end,
                start
                    .saturating_add(HEADER_OFFSET)
                    .saturating_add(header_size),
                sig_size,
            ))
        } else {
            Phase::Skip { end }
        };
    }

    fn match_byte(&mut self, byte: u8, mut signature: Signature) -> Signature {
        let Some(expected) = self.certificate.get(signature.position) else {
            return signature;
        };

        if signature.failed || self.offset < signature.data_start() {
            return signature;
        }

        if signature.start.saturating_add(signature.size) > signature.end {
            signature.failed = true;

            return signature;
        }

        if self.certificate.len() > usize::try_from(signature.data_len()).unwrap_or(usize::MAX) {
            signature.failed = true;

            return signature;
        }

        if byte == *expected {
            signature.position = signature.position.saturating_add(1);
            self.list_match = signature.position == self.certificate.len();
        } else {
            signature.failed = true;
        }

        signature
    }

    // Confirms a match only once the whole list has been consumed.
    const fn finish_list(&mut self) {
        if self.list_match {
            self.matched = true;
        }
        self.list_match = false;
        self.restart_header();
    }

    const fn restart_header(&mut self) {
        self.phase = Phase::Header;
        self.filled = 0;
    }

    const fn finished(&self) -> bool {
        self.matched || matches!(self.phase, Phase::Done)
    }
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    bytes
        .get(offset..offset.saturating_add(4))
        .and_then(|chunk| chunk.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}
