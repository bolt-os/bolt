// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Page tables, in the Sv39, Sv48 and Sv57 format (RISC-V Privileged
//! Architecture, version 1.13, sections 12.4 to 12.6).
//!
//! Every level of every mode has the same format: a 4 KiB table of 512
//! 8-byte entries, each of which is a leaf, mapping a page as large as its
//! level covers, or a link to the next level's table.

use bitfield::{bitenum, bitfield};

/// log2 of the size of a base page.
pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_SIZE: usize = 1 << PAGE_SHIFT;

/// log2 of the number of entries in a table: each level resolves this many
/// more bits of an address.
pub const PTABLE_SHIFT: u32 = 9;

/// The size of a leaf in a level-1 table, a megapage.
pub const PAGE_SIZE_2M: usize = 1 << (PAGE_SHIFT + PTABLE_SHIFT);

/// The kernel image's virtual address: the base of the top 1 GiB, the
/// range a level-2 table's entries cover. The kernel's level-2 table is
/// linked in the last entry of the table above it, and that one in the last
/// entry of the one above, up to the root, so this is the same address in
/// every mode.
pub const KERNEL_START: usize = 0usize.wrapping_sub(1 << (PAGE_SHIFT + 2 * PTABLE_SHIFT));

bitfield! {
    /// A page table entry.
    ///
    /// An entry is a leaf if any of `R`, `W` or `X` is set, and a link to
    /// the next level's table otherwise. In a link, `A`, `D` and `U` are
    /// reserved and must be clear.
    pub struct Pte: u64 {
        /// The entry is valid; the other bits mean nothing unless it is.
        V: 0,
        /// The page is readable.
        R: 1,
        /// The page is writable. A writable page must also be readable.
        W: 2,
        /// The page is executable.
        X: 3,
        /// U-mode may access the page, and S-mode only with `sstatus.SUM`.
        U: 4,
        /// The mapping is in every address space, so `sfence.vma` with an
        /// ASID doesn't flush it. In a link, it applies to every mapping
        /// below.
        G: 5,
        /// The page has been accessed. Hardware may set it, or fault so
        /// that software does; the kernel sets it up front.
        A: 6,
        /// The page has been written. As for `A`.
        D: 7,
        /// Reserved for software.
        rsw: 8..10,
        /// The physical page number of the page, or of the next table. A
        /// leaf above level 0 must be aligned to its size: the low bits
        /// that its level covers are zero.
        ppn: 10..54,
        /// The page's memory type, overriding the physical memory
        /// attributes (Svpbmt).
        pbmt: 61..63 as Option<Pbmt>,
        /// The entry is part of a naturally aligned power-of-two range of
        /// entries (Svnapot).
        N: 63,
    }
}

/// Where `ppn` starts in a [`Pte`]. A physical address shifted right by
/// `PAGE_SHIFT - PTE_PPN_SHIFT` is in place for it, once masked.
pub const PTE_PPN_SHIFT: u32 = Pte::ppn_mask().bits().trailing_zeros();

bitenum! {
    /// A page's memory type, in a [`Pte`]'s `pbmt` (Svpbmt).
    pub enum Pbmt: u8 {
        /// The physical memory attributes of the address: no override.
        Pma = 0,
        /// Non-cacheable, idempotent, weakly ordered main memory.
        Nc = 1,
        /// Non-cacheable, non-idempotent, strongly ordered I/O.
        Io = 2,
    }
}
