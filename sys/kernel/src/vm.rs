// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Virtual memory.

mod addr;
pub mod phys;

pub use addr::{PhysAddr, VirtAddr};

pub use crate::arch::mmu::{PAGE_OFFSET_MASK, PAGE_SHIFT, PAGE_SIZE};

pub type Result<T, E = Error> = core::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    MemoryMapFull,
    OutOfMemory,
}

pub fn bootstrap() {
    phys::bootstrap();
}
