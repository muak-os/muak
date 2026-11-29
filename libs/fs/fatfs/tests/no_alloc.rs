//! Proves the metadata path is allocation free.
//!
//! The counting allocator below exists only to observe the builder, so it must stay confined to
//! this test binary.

use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicUsize, Ordering};
use std::alloc::System;
use std::sync::Mutex;

// `#[global_allocator]` requires `unsafe impl`; this is the only way to observe allocations.
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static GLOBAL: Counting = Counting;

struct Counting;

// SAFETY: every method forwards to the system allocator with the same layout it received, and the
// counter update is an atomic that cannot allocate or unwind.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the layout is passed through unchanged to the system allocator, which honours the
        // same contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout came from this allocator, which forwards them unchanged to
        // the system allocator.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[cfg(test)]
mod tests {
    use fatfs::arena::Scratch;
    use fatfs::builder;
    use fatfs::error::{FatError, Result};
    use fatfs::types::{FileMeta, MIN_IMAGE_SIZE};

    use super::*;

    /// Serializes the tests when they share one process, so the shared counter cannot race.
    static LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn precompute_and_build_do_not_allocate() {
        // ARRANGE
        // The guard covers the whole test because `cargo test` runs both tests as threads.
        let _guard = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Every buffer the builder borrows is allocated before the counter is armed.
        let names = ["EFI/BOOT/BOOTAA64.EFI", "EFI/grub.cfg", "config.txt"];
        let payloads = [vec![0x5A_u8; 5000], vec![0x11_u8; 41], vec![0x22_u8; 13]];
        let metas: Vec<FileMeta<'_>> = names
            .iter()
            .zip(&payloads)
            .map(|(&path, payload)| FileMeta::new(path, u64::try_from(payload.len()).unwrap_or(0)))
            .collect();
        let total = metas.iter().map(|file| file.size).sum::<u64>();
        let image_size = builder::image_size_for(total).expect("the image size must compute");
        let mut words = vec![0_u64; Scratch::words_for(&metas)];
        let mut readers: Vec<&[u8]> = payloads.iter().map(Vec::as_slice).collect();
        let mut image = vec![0_u8; usize::try_from(image_size).unwrap_or(0)];
        let mut sink = image.as_mut_slice();
        ALLOCATIONS.store(0, Ordering::SeqCst);

        // ACT
        let result = (|| -> Result<()> {
            let precomputed = builder::precompute(&metas, image_size, Scratch::new(&mut words))?;
            builder::build(&precomputed, &mut readers, &mut sink)
        })();

        // ASSERT
        assert!(result.is_ok(), "the build must succeed: {result:?}");
        assert_eq!(
            ALLOCATIONS.load(Ordering::SeqCst),
            0,
            "precompute and build must not touch the heap"
        );
        assert_allocator_is_live();
    }

    #[test]
    fn format_does_not_allocate() {
        // ARRANGE
        // The guard covers the whole test because `cargo test` runs both tests as threads.
        let _guard = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut image = vec![0_u8; usize::try_from(MIN_IMAGE_SIZE).unwrap_or(0)];
        let mut sink = image.as_mut_slice();
        ALLOCATIONS.store(0, Ordering::SeqCst);

        // ACT
        let result = builder::format(&mut sink, MIN_IMAGE_SIZE);

        // ASSERT
        assert!(result.is_ok(), "the format must succeed: {result:?}");
        assert_eq!(
            ALLOCATIONS.load(Ordering::SeqCst),
            0,
            "format must not touch the heap"
        );
        assert_allocator_is_live();
        assert_queries_and_errors_do_not_allocate();
    }

    /// Proves the counting allocator is the one in force, so a zero count is meaningful.
    fn assert_allocator_is_live() {
        let before = ALLOCATIONS.load(Ordering::SeqCst);
        let probe = vec![0_u8; 1];
        assert!(
            ALLOCATIONS.load(Ordering::SeqCst) > before,
            "the counting allocator must observe allocations"
        );
        drop(probe);
    }

    /// Proves the sizing query and an error exit stay allocation free as well.
    fn assert_queries_and_errors_do_not_allocate() {
        // ARRANGE
        // The liveness control above bumped the counter, so it is re-armed for these paths.
        let mut no_words: [u64; 0] = [];
        ALLOCATIONS.store(0, Ordering::SeqCst);

        // ACT
        let sized = builder::image_size_for(MIN_IMAGE_SIZE);
        let rejected = builder::precompute(&[], MIN_IMAGE_SIZE, Scratch::new(&mut no_words));

        // ASSERT
        assert!(sized.is_ok(), "the size query must succeed: {sized:?}");
        assert!(
            matches!(rejected, Err(FatError::ScratchTooSmall { .. })),
            "an empty scratch must be rejected: {rejected:?}"
        );
        assert_eq!(
            ALLOCATIONS.load(Ordering::SeqCst),
            0,
            "the query and error paths must not touch the heap"
        );
    }
}
