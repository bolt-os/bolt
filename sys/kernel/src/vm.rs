// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Virtual memory.

mod addr;

pub use addr::{PhysAddr, VirtAddr};

/// The log2 of [`PAGE_SIZE`].
pub const PAGE_SHIFT: usize = 12;
/// The size of a base page, in bytes.
pub const PAGE_SIZE: usize = 1 << PAGE_SHIFT;
/// The mask of the bits of an address that are its offset into its page.
pub const PAGE_OFFSET_MASK: usize = PAGE_SIZE - 1;
