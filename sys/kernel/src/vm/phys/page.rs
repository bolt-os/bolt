// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Pages of physical memory.

use core::sync::atomic::{AtomicU8, Ordering};

use crate::vm::{PAGE_SHIFT, PhysAddr};

/// A page of physical memory.
///
/// Each page of physical memory managed by [`vm`](crate::vm) is represented by a `Page` structure.
pub struct Page {
    ppn: u32,
    state: AtomicU8,
}

// Keep `Page` as small as possible: don't exceed a cache line unknowingly.
const _: () = assert!(size_of::<Page>() <= 64);

impl Page {
    pub(super) fn new(ppn: u32) -> Page {
        Self {
            ppn,
            state: AtomicU8::new(PageState::Reserved as u8),
        }
    }

    /// Returns the physical address of the page.
    pub fn phys(&self) -> PhysAddr {
        PhysAddr::new((self.ppn as usize) << PAGE_SHIFT)
    }

    /// Returns the current state of the page.
    pub fn state(&self) -> PageState {
        let value = self.state.load(Ordering::Relaxed);
        // SAFETY: `state` is only ever set from a `PageState`.
        unsafe { core::mem::transmute(value) }
    }

    /// Sets the page's state.
    ///
    /// The store is relaxed: whatever changes a page's state orders it against other users of
    /// the page, for example by holding the lock that owns pages in that state.
    pub(super) fn set_state(&self, state: PageState) {
        self.state.store(state as u8, Ordering::Relaxed)
    }
}

/// What a page of physical memory is being used for.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageState {
    /// In use since before the page array existed, by firmware, the kernel image, the device
    /// tree, or the page array itself, and never handed out.
    Reserved,
    /// Free to be allocated.
    Free,
}
