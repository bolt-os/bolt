// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

use bitfield::bitenum;

use crate::arch::riscv::mmu::{PAGE_SHIFT, PTABLE_SHIFT};

csr! {
    /// The supervisor address translation and protection register.
    ///
    /// Writing it changes the translation of every address, including the
    /// next instruction's. Writing a `mode` the hart doesn't support has no
    /// effect at all, which is how the supported modes are found.
    pub struct Satp(satp) {
        /// The physical page number of the root page table.
        ppn: 0..44,
        /// The address space ID, which tags the translations cached for it.
        asid: 44..60,
        /// The translation scheme.
        mode: 60..64 as Option<Mode>,
    }
}

bitenum! {
    /// A translation scheme, in `satp`'s `mode`.
    pub enum Mode: u8 {
        /// No translation: virtual addresses are physical addresses.
        Bare = 0,
        /// 39-bit virtual addresses, 3-level page tables.
        Sv39 = 8,
        /// 48-bit virtual addresses, 4-level page tables.
        Sv48 = 9,
        /// 57-bit virtual addresses, 5-level page tables.
        Sv57 = 10,
    }
}

impl Satp {
    /// Where `mode` starts.
    pub const MODE_SHIFT: u32 = Self::mode_mask().bits().trailing_zeros();
}

impl Mode {
    /// The number of levels of page tables.
    pub const fn levels(self) -> u32 {
        match self {
            Self::Bare => 0,
            Self::Sv39 => 3,
            Self::Sv48 => 4,
            Self::Sv57 => 5,
        }
    }

    /// log2 of the size of a leaf in the root table, the largest page the
    /// mode maps: 1 GiB for Sv39, 512 GiB for Sv48, 256 TiB for Sv57.
    pub const fn max_page_shift(self) -> u32 {
        assert!(self.levels() > 0, "Bare maps no pages");
        PAGE_SHIFT + PTABLE_SHIFT * (self.levels() - 1)
    }

    /// The number of bits in a virtual address: 39, 48 or 57. The bits above
    /// them copy the top one, so the lower half is user space and the upper
    /// half the kernel's.
    pub const fn virt_addr_bits(self) -> u32 {
        assert!(self.levels() > 0, "Bare translates nothing");
        PAGE_SHIFT + PTABLE_SHIFT * self.levels()
    }
}
