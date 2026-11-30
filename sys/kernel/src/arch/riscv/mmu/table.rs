// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Page tables, and the code that walks and changes them.
//!
//! The format is Sv39's, Sv48's and Sv57's (RISC-V Privileged Architecture, version 1.13, sections
//! 12.4 to 12.6). Every level of every mode has the same format: a 4 KiB table of 512 8-byte
//! entries, each of which is a leaf, mapping a page as large as its level covers, or a link to the
//! next level's table.
//!
//! A [`PageTable`] works on one tree, from its root. It takes no locks and flushes no TLB entries:
//! its caller keeps others from changing the same tree, and flushes after changing or removing a
//! mapping. Every table is reached through the direct map, and new ones come from a [`TableAlloc`].
//!
//! A caller that holds a spin lock around a tree can't wait for memory while it walks, so it fills
//! a reserve of [`max_new_tables`](PageTable::max_new_tables) tables before taking the lock, and
//! passes the reserve as the `TableAlloc`.
//!
//! Levels are counted as the privileged spec counts them: level 0 is the table of 4 KiB pages, and
//! the root is level 2 under Sv39, 3 under Sv48, 4 under Sv57.

use core::alloc::AllocError;
use core::sync::atomic::{AtomicU64, Ordering};

use bitfield::{bitenum, bitfield};

use super::{PAGE_SHIFT, PAGE_SIZE, phys_to_ptr};
use crate::{
    arch::riscv::csr::Mode,
    vm::{PhysAddr, VirtAddr},
};

/// log2 of the number of entries in a table.
///
/// Each level of table resolves this many more bits of an address.
pub const PTABLE_SHIFT: u32 = 9;

/// The number of entries in a table.
pub const TABLE_ENTRIES: usize = 1 << PTABLE_SHIFT;

bitfield! {
    /// A page table entry.
    ///
    /// An entry is a leaf if any of `R`, `W` or `X` is set, and a link to the next level's table
    /// otherwise. In a link, `A`, `D` and `U` are reserved and must be clear.
    pub struct Pte: u64 {
        /// The entry is valid; the other bits mean nothing unless it is.
        V: 0,
        /// The page is readable.
        R: 1,
        /// The page is writable.
        ///
        /// A writable page must also be readable.
        W: 2,
        /// The page is executable.
        X: 3,
        /// U-mode may access the page, and S-mode only with `sstatus.SUM`.
        U: 4,
        /// The mapping is in every address space.
        ///
        /// `sfence.vma` with an ASID doesn't flush it. In a link, it applies to every mapping
        /// below.
        G: 5,
        /// The page has been accessed.
        ///
        /// Hardware may set it, or fault so that software does; the kernel sets it up front.
        A: 6,
        /// The page has been written.
        ///
        /// As for `A`.
        D: 7,
        /// Reserved for software.
        rsw: 8..10,
        /// The physical page number of the page, or of the next table.
        ///
        /// A leaf above level 0 must be aligned to its size: the low bits that its level covers
        /// are zero.
        ppn: 10..54,
        /// The page's memory type, overriding the physical memory attributes (Svpbmt).
        pbmt: 61..63 as Option<Pbmt>,
        /// The entry is part of a naturally aligned power-of-two range of entries (Svnapot).
        N: 63,
    }
}

/// Where `ppn` starts in a [`Pte`].
///
/// A physical address shifted right by `PAGE_SHIFT - PTE_PPN_SHIFT` is in place for it, once
/// masked.
pub const PTE_PPN_SHIFT: u32 = Pte::ppn_mask().bits().trailing_zeros();

impl Pte {
    /// The flags a caller may give a leaf.
    ///
    /// The rest (`V`, `ppn` and `N`) are set where the entry is made.
    pub const LEAF_FLAGS: Self = Self::R
        .union(Self::W)
        .union(Self::X)
        .union(Self::U)
        .union(Self::G)
        .union(Self::A)
        .union(Self::D)
        .union(Self::rsw_mask())
        .union(Self::pbmt_mask());

    /// A valid leaf for the frame at `pa`, with `flags`.
    ///
    /// `flags` should pass [`is_leaf_flags`](Self::is_leaf_flags).
    pub const fn leaf(pa: PhysAddr, flags: Self) -> Self {
        flags
            .union(Self::V)
            .with_ppn((pa.as_usize() >> PAGE_SHIFT) as u64)
    }

    /// A link to the table at `table`.
    ///
    /// Never global: `G` in a link would make every mapping below it global, and each leaf says so
    /// itself.
    pub const fn link(table: PhysAddr) -> Self {
        Self::V.with_ppn((table.as_usize() >> PAGE_SHIFT) as u64)
    }

    /// Whether the entry is a leaf, if it's valid.
    ///
    /// A leaf has any of `R`, `W` and `X` set; any other valid entry is a link to the next table.
    pub const fn is_leaf(self) -> bool {
        const RWX: Pte = Pte::R.union(Pte::W).union(Pte::X);
        self.intersection(RWX).bits() != 0
    }

    /// The frame the entry points to: a page's, or the next table's.
    pub const fn frame(self) -> PhysAddr {
        PhysAddr::new((self.ppn() as usize) << PAGE_SHIFT)
    }

    /// Whether these are flags a leaf may have.
    ///
    /// They must be only [`LEAF_FLAGS`](Self::LEAF_FLAGS), with at least one of `R`, `W` and `X`,
    /// `W` only with `R`, and a `pbmt` that isn't reserved.
    pub const fn is_leaf_flags(self) -> bool {
        self.difference(Self::LEAF_FLAGS).bits() == 0
            && self.is_leaf()
            && (!self.contains(Self::W) || self.contains(Self::R))
            && self.pbmt().is_some()
    }
}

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

/// A page table: a page of entries.
///
/// The hardware's page walker may read an entry at any time, on any hart that can reach the table,
/// so every entry is an atomic and changes with a single store.
#[repr(C, align(4096))]
pub struct Table([AtomicU64; TABLE_ENTRIES]);

const _: () = assert!(size_of::<Table>() == PAGE_SIZE);

impl Table {
    /// A table of empty entries.
    pub const fn new() -> Self {
        Self([const { AtomicU64::new(0) }; TABLE_ENTRIES])
    }

    fn entry(&self, index: usize) -> Pte {
        Pte::from_bits(self.0[index].load(Ordering::Relaxed))
    }

    /// Sets entry `index` to `pte`, with one store.
    ///
    /// The store is a release, so that a table filled in before it's linked is seen filled in by
    /// whoever walks to it in software. The hardware walker needs an `sfence.vma` as well.
    fn set_entry(&self, index: usize, pte: Pte) {
        self.0[index].store(pte.bits(), Ordering::Release);
    }
}

/// Where a [`PageTable`]'s new tables come from.
///
/// It's passed to each call that may need tables, as `&mut`, so it's never shared while in use: a
/// reserve filled before taking a lock belongs to the lock's holder, and an allocator behind it has
/// locks of its own.
///
/// # Safety
///
/// [`alloc_table`](Self::alloc_table) returns a table inside the direct map, of empty entries, that
/// nothing else uses. A tree the hardware walks links it, so a table that's in use for something
/// else can map memory where it doesn't belong.
pub unsafe trait TableAlloc {
    /// A new table, all of its entries empty.
    fn alloc_table(&mut self) -> Result<PhysAddr, AllocError>;
}

/// The size of a leaf.
///
/// Each level of table has its own: a mode with `n` levels has the first `n` sizes.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PageSize {
    Size4K,
    Size2M,
    Size1G,
    Size512G,
    Size256T,
}

impl PageSize {
    /// The level of the tables whose entries map pages of this size.
    pub const fn level(self) -> u32 {
        self as u32
    }

    /// log2 of the size.
    pub const fn shift(self) -> u32 {
        PAGE_SHIFT + PTABLE_SHIFT * self.level()
    }

    /// The size in bytes.
    pub const fn bytes(self) -> usize {
        1 << self.shift()
    }

    /// The size of a leaf at `level`.
    const fn at_level(level: u32) -> Self {
        match level {
            0 => Self::Size4K,
            1 => Self::Size2M,
            2 => Self::Size1G,
            3 => Self::Size512G,
            4 => Self::Size256T,
            _ => panic!("no such level"),
        }
    }
}

/// Why a [`PageTable`] operation failed.
///
/// Nothing was changed, except that [`map`] and [`split`] may leave new, empty tables linked
/// when they run out of them.
///
/// [`map`]: PageTable::map
/// [`split`]: PageTable::split
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapError {
    /// The virtual address isn't canonical.
    ///
    /// Its bits above the mode's don't all copy the top one.
    NonCanonical,
    /// An address isn't a multiple of the page size.
    Misaligned,
    /// The mode has no pages of that size, or a 4 KiB page can't be split.
    BadSize,
    /// The flags aren't a leaf's.
    ///
    /// They have none of `R`, `W` and `X`, `W` without `R`, a reserved `pbmt`, or bits a caller
    /// doesn't set (`V`, `ppn`, `N`).
    BadFlags,
    /// Something is mapped there already: a page, or a table of smaller ones.
    Occupied,
    /// Nothing is mapped there.
    NotMapped,
    /// A larger page covers the address.
    ///
    /// [`split`](PageTable::split) it first.
    InLargePage,
    /// The address is mapped in smaller pages than the size given.
    SmallerPages,
    /// The `TableAlloc` had no more tables.
    NoMemory,
}

/// A tree of page tables in one mode, from its root.
pub struct PageTable {
    root: PhysAddr,
    mode: Mode,
}

impl PageTable {
    /// The tree whose root table is at `root`.
    ///
    /// # Safety
    ///
    /// `root` must be the physical address of a valid page table in `mode`'s format.
    /// The address must be accessible through the direct map, along with all table addresses
    /// in the tree.
    ///
    /// All modifications to the page tables must happen through the returned `PageTable` while
    /// it exists.
    pub const unsafe fn from_root(root: PhysAddr, mode: Mode) -> Self {
        assert!(!matches!(mode, Mode::Bare), "Bare has no page tables");
        Self { root, mode }
    }

    pub const fn root(&self) -> PhysAddr {
        self.root
    }

    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// The most tables [`map`](Self::map) can take from its `TableAlloc` for a page of `size`.
    ///
    /// One for each level between the root and the page's, when none of them exists yet.
    pub const fn max_new_tables(&self, size: PageSize) -> usize {
        (self.mode.levels() - 1).saturating_sub(size.level()) as usize
    }

    /// Maps the page of `size` at `va` to the frame at `pa`, with `flags`.
    ///
    /// `flags` must be those of a leaf [`Pte`] (see [`MapError::BadFlags`]).
    /// `V` is added along with the PPN. A caller that wants accessed and dirty pages to never
    /// fault sets `A` and `D` themselves.
    ///
    /// Tables missing on the way down are allocated from `alloc`,
    /// at most [`max_new_tables`](Self::max_new_tables) of them.
    ///
    /// # Safety
    ///
    /// If any hart can walk this tree, the new mapping must be one its code is prepared for: `pa`
    /// is memory that may be reached at `va` with `flags`.
    pub unsafe fn map<A: TableAlloc + ?Sized>(
        &mut self,
        va: VirtAddr,
        pa: PhysAddr,
        size: PageSize,
        flags: Pte,
        alloc: &mut A,
    ) -> Result<(), MapError> {
        self.check(va, size)?;
        if !pa.is_aligned(size.bytes()) {
            return Err(MapError::Misaligned);
        }
        if !flags.is_leaf_flags() {
            return Err(MapError::BadFlags);
        }

        let mut table = self.root;
        for level in (size.level() + 1..self.mode.levels()).rev() {
            let index = index(va, level);
            let pte = self.table(table).entry(index);
            table = if !pte.contains(Pte::V) {
                let new = alloc
                    .alloc_table()
                    .map_err(|AllocError| MapError::NoMemory)?;
                self.table(table).set_entry(index, Pte::link(new));
                new
            } else if pte.is_leaf() {
                return Err(MapError::InLargePage);
            } else {
                pte.frame()
            };
        }

        let index = index(va, size.level());
        let table = self.table(table);
        if table.entry(index).contains(Pte::V) {
            return Err(MapError::Occupied);
        }
        table.set_entry(index, Pte::leaf(pa, flags));
        Ok(())
    }

    /// Removes the page of `size` at `va`, and returns its entry.
    ///
    /// The caller flushes it from the TLB.
    ///
    /// # Safety
    ///
    /// If any hart can walk this tree, nothing may still rely on the mapping.
    pub unsafe fn unmap(&mut self, va: VirtAddr, size: PageSize) -> Result<Pte, MapError> {
        let (table, index, old) = self.leaf_entry(va, size)?;
        table.set_entry(index, Pte::empty());
        Ok(old)
    }

    /// Changes the flags of the page of `size` at `va` to `flags`, and returns its old entry.
    ///
    /// `flags` must be a leaf's, as for [`map`](Self::map). The caller flushes the old entry from
    /// the TLB.
    ///
    /// # Safety
    ///
    /// As for [`map`](Self::map), with the page's frame as `pa`; and if the change takes anything
    /// away, nothing may still rely on it.
    pub unsafe fn protect(
        &mut self,
        va: VirtAddr,
        size: PageSize,
        flags: Pte,
    ) -> Result<Pte, MapError> {
        if !flags.is_leaf_flags() {
            return Err(MapError::BadFlags);
        }
        let (table, index, old) = self.leaf_entry(va, size)?;
        table.set_entry(index, Pte::leaf(old.frame(), flags));
        Ok(old)
    }

    /// Replaces the large page that maps `va` with a table of pages one size smaller, and returns
    /// the new size.
    ///
    /// The new pages have the old one's flags, and its frames. Every address still translates as
    /// before, so the old entry may stay in TLBs until the next flush.
    pub fn split<A: TableAlloc + ?Sized>(
        &mut self,
        va: VirtAddr,
        alloc: &mut A,
    ) -> Result<PageSize, MapError> {
        self.check_va(va)?;
        let (table, index, old, size) = self.find_leaf(va).ok_or(MapError::NotMapped)?;
        if size == PageSize::Size4K {
            return Err(MapError::BadSize);
        }
        let child_size = PageSize::at_level(size.level() - 1);

        let new = alloc
            .alloc_table()
            .map_err(|AllocError| MapError::NoMemory)?;
        let new_table = self.table(new);
        for i in 0..TABLE_ENTRIES {
            let pte = old.with_ppn(old.ppn() + ((i * child_size.bytes()) >> PAGE_SHIFT) as u64);
            new_table.set_entry(i, pte);
        }
        self.table(table).set_entry(index, Pte::link(new));
        Ok(child_size)
    }

    /// What `va` translates to.
    ///
    /// Returns the physical address, the size of the page it's in, and that page's entry; or `None`
    /// if `va` isn't mapped, or isn't canonical.
    pub fn translate(&self, va: VirtAddr) -> Option<(PhysAddr, PageSize, Pte)> {
        self.check_va(va).ok()?;
        let (_, _, pte, size) = self.find_leaf(va)?;
        let offset = va.as_usize() & (size.bytes() - 1);
        Some((pte.frame() + offset, size, pte))
    }

    /// The table at `table`, one of this tree's.
    fn table(&self, table: PhysAddr) -> &Table {
        // SAFETY: Every table of the tree is inside the direct map (see `from_root` and
        // `TableAlloc`), and stays there while the tree uses it.
        unsafe { &*phys_to_ptr::<Table>(table) }
    }

    fn check_va(&self, va: VirtAddr) -> Result<(), MapError> {
        let unused = usize::BITS - self.mode.virt_addr_bits();
        let va = va.as_usize();
        if (((va << unused) as isize) >> unused) as usize == va {
            Ok(())
        } else {
            Err(MapError::NonCanonical)
        }
    }

    /// Checks that `va` is canonical and aligned to `size`, which the mode must have.
    fn check(&self, va: VirtAddr, size: PageSize) -> Result<(), MapError> {
        self.check_va(va)?;
        if size.level() >= self.mode.levels() {
            return Err(MapError::BadSize);
        }
        if !va.is_aligned(size.bytes()) {
            return Err(MapError::Misaligned);
        }
        Ok(())
    }

    /// The entry of the page of exactly `size` at `va`.
    ///
    /// Returns its table, its index there, and the entry.
    fn leaf_entry(&self, va: VirtAddr, size: PageSize) -> Result<(&Table, usize, Pte), MapError> {
        self.check(va, size)?;
        let mut table = self.root;
        for level in (size.level() + 1..self.mode.levels()).rev() {
            let pte = self.table(table).entry(index(va, level));
            if !pte.contains(Pte::V) {
                return Err(MapError::NotMapped);
            }
            if pte.is_leaf() {
                return Err(MapError::InLargePage);
            }
            table = pte.frame();
        }
        let index = index(va, size.level());
        let table = self.table(table);
        let pte = table.entry(index);
        if !pte.contains(Pte::V) {
            Err(MapError::NotMapped)
        } else if !pte.is_leaf() {
            Err(MapError::SmallerPages)
        } else {
            Ok((table, index, pte))
        }
    }

    /// The leaf that maps `va`, at whatever level.
    ///
    /// Returns its table, its index there, the entry, and the page's size.
    fn find_leaf(&self, va: VirtAddr) -> Option<(PhysAddr, usize, Pte, PageSize)> {
        let mut table = self.root;
        for level in (0..self.mode.levels()).rev() {
            let index = index(va, level);
            let pte = self.table(table).entry(index);
            if !pte.contains(Pte::V) {
                return None;
            }
            if pte.is_leaf() {
                return Some((table, index, pte, PageSize::at_level(level)));
            }
            table = pte.frame();
        }
        // A link at level 0 is reserved; the hardware faults on it.
        None
    }
}

/// The index of `va`'s entry in a table at `level`.
fn index(va: VirtAddr, level: u32) -> usize {
    (va.as_usize() >> (PAGE_SHIFT + PTABLE_SHIFT * level)) & (TABLE_ENTRIES - 1)
}

#[cfg(ktest)]
mod tests {
    use core::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::arch::riscv::mmu::{self, KERNEL_START};
    use crate::kern::ktest::ktest;

    /// Tables for the tests' own trees, which no hart walks.
    static POOL: [Table; 16] = [const { Table::new() }; 16];

    /// Tables for the test that maps into the kernel's own tree.
    ///
    /// They stay linked there, so they're never handed out again.
    static LIVE_POOL: [Table; 4] = [const { Table::new() }; 4];

    /// Tables from a pool of statics in the image, which the direct map covers.
    struct StaticTables {
        pool: &'static [Table],
        next: usize,
    }

    impl StaticTables {
        /// The tables of `pool`, cleared.
        ///
        /// Tests run one at a time, so no tree from an earlier test still uses `POOL`, and
        /// `LIVE_POOL` is used once.
        fn new(pool: &'static [Table]) -> Self {
            for table in pool {
                for entry in &table.0 {
                    entry.store(0, Ordering::Relaxed);
                }
            }
            Self { pool, next: 0 }
        }

        /// A tree of the test's own, with a root from the pool.
        fn new_tree(&mut self, mode: Mode) -> PageTable {
            let root = self.alloc_table().unwrap();
            // SAFETY: The root is a new, empty table in the image, which the direct map covers, and
            // only the tree changes it.
            unsafe { PageTable::from_root(root, mode) }
        }
    }

    // SAFETY: Each table is a static in the image, which the direct map covers, handed out once
    // after being cleared.
    unsafe impl TableAlloc for StaticTables {
        fn alloc_table(&mut self) -> Result<PhysAddr, AllocError> {
            let table = self.pool.get(self.next).ok_or(AllocError)?;
            self.next += 1;
            Ok(image_phys(table))
        }
    }

    /// The physical address of a static in the image.
    fn image_phys<T>(value: &'static T) -> PhysAddr {
        let va = (value as *const T).addr();
        PhysAddr::new(va.wrapping_sub(mmu::info().kern_vmoffset))
    }

    // Changing the tests' own trees, which no hart walks, so any change is safe. The test of the
    // kernel's tree calls the methods itself.

    fn map(
        tree: &mut PageTable,
        va: usize,
        pa: usize,
        size: PageSize,
        flags: Pte,
        tables: &mut StaticTables,
    ) -> Result<(), MapError> {
        // SAFETY: No hart walks the tests' own trees.
        unsafe { tree.map(VirtAddr::new(va), PhysAddr::new(pa), size, flags, tables) }
    }

    fn unmap(tree: &mut PageTable, va: usize, size: PageSize) -> Result<Pte, MapError> {
        // SAFETY: No hart walks the tests' own trees.
        unsafe { tree.unmap(VirtAddr::new(va), size) }
    }

    fn protect(
        tree: &mut PageTable,
        va: usize,
        size: PageSize,
        flags: Pte,
    ) -> Result<Pte, MapError> {
        // SAFETY: No hart walks the tests' own trees.
        unsafe { tree.protect(VirtAddr::new(va), size, flags) }
    }

    /// Where `va` goes, without the entry.
    fn translate(tree: &PageTable, va: usize) -> Option<(usize, PageSize)> {
        let (pa, size, _) = tree.translate(VirtAddr::new(va))?;
        Some((pa.as_usize(), size))
    }

    const KERNEL_RW: Pte = Pte::R
        .union(Pte::W)
        .union(Pte::G)
        .union(Pte::A)
        .union(Pte::D);
    const USER_RX: Pte = Pte::R.union(Pte::X).union(Pte::U).union(Pte::A);

    ktest! {
        fn map_and_translate_every_size() {
            for mode in [Mode::Sv39, Mode::Sv48, Mode::Sv57] {
                let mut tables = StaticTables::new(&POOL);
                let mut tree = tables.new_tree(mode);
                for level in 0..mode.levels() {
                    let size = PageSize::at_level(level);
                    // Each size in a root entry of its own, in the lower half.
                    let base = (level as usize + 1) << (mode.virt_addr_bits() - 4);
                    let frame = 3 * size.bytes();
                    map(&mut tree, base, frame, size, USER_RX, &mut tables).unwrap();
                    assert_eq!(translate(&tree, base + 0x123), Some((frame + 0x123, size)));
                    let (_, _, pte) = tree.translate(VirtAddr::new(base)).unwrap();
                    assert!(pte.contains(Pte::V.union(USER_RX)));
                    assert_eq!(translate(&tree, base + size.bytes()), None);
                }
            }
        }

        fn kernel_addresses_go_in_the_top_entry() {
            let mut tables = StaticTables::new(&POOL);
            let mut tree = tables.new_tree(Mode::Sv48);
            let base = KERNEL_START - PageSize::Size2M.bytes();
            map(&mut tree, base, 0x8000_0000, PageSize::Size2M, KERNEL_RW, &mut tables).unwrap();
            let root = tree.table(tree.root());
            assert!(root.entry(TABLE_ENTRIES - 1).contains(Pte::V));
            for i in 0..TABLE_ENTRIES - 1 {
                assert_eq!(root.entry(i), Pte::empty());
            }
            assert_eq!(
                translate(&tree, base + 0x1000),
                Some((0x8000_1000, PageSize::Size2M))
            );
        }

        fn bad_requests_change_nothing() {
            let mut tables = StaticTables::new(&POOL);
            let mut tree = tables.new_tree(Mode::Sv39);
            let size_4k = PageSize::Size4K;
            let size_2m = PageSize::Size2M;
            // Bit 38 set and the bits above clear: not canonical under Sv39.
            assert_eq!(
                map(&mut tree, 1 << 38, 0, size_4k, KERNEL_RW, &mut tables),
                Err(MapError::NonCanonical)
            );
            assert_eq!(
                map(&mut tree, 0x1000, 0, size_2m, KERNEL_RW, &mut tables),
                Err(MapError::Misaligned)
            );
            assert_eq!(
                map(&mut tree, 0x20_0000, 0x1000, size_2m, KERNEL_RW, &mut tables),
                Err(MapError::Misaligned)
            );
            assert_eq!(
                map(&mut tree, 0, 0, PageSize::Size512G, KERNEL_RW, &mut tables),
                Err(MapError::BadSize)
            );
            let bad_flags = [Pte::empty(), Pte::W, Pte::W.union(Pte::X), Pte::R.union(Pte::V)];
            for flags in bad_flags.into_iter().chain([Pte::R.union(Pte::N)]) {
                assert_eq!(
                    map(&mut tree, 0x1000, 0, size_4k, flags, &mut tables),
                    Err(MapError::BadFlags)
                );
            }
            // Nothing was allocated past the root, which is still empty.
            assert_eq!(tables.next, 1);
            for i in 0..TABLE_ENTRIES {
                assert_eq!(tree.table(tree.root()).entry(i), Pte::empty());
            }
        }

        fn overlaps_are_refused() {
            let mut tables = StaticTables::new(&POOL);
            let mut tree = tables.new_tree(Mode::Sv39);
            let base = 0x4000_0000;
            map(&mut tree, base, 0, PageSize::Size2M, KERNEL_RW, &mut tables).unwrap();
            assert_eq!(
                map(&mut tree, base, 0, PageSize::Size2M, KERNEL_RW, &mut tables),
                Err(MapError::Occupied)
            );
            assert_eq!(
                map(&mut tree, base + 0x1000, 0, PageSize::Size4K, KERNEL_RW, &mut tables),
                Err(MapError::InLargePage)
            );
            // A 1 GiB page where a table of 2 MiB pages is.
            assert_eq!(
                map(&mut tree, base, 0, PageSize::Size1G, KERNEL_RW, &mut tables),
                Err(MapError::Occupied)
            );
        }

        fn unmap_removes_only_its_page() {
            let mut tables = StaticTables::new(&POOL);
            let mut tree = tables.new_tree(Mode::Sv48);
            for i in 0..3 {
                let addr = 0x1_0000 + i * 0x1000;
                map(&mut tree, addr, addr, PageSize::Size4K, KERNEL_RW, &mut tables).unwrap();
            }
            let old = unmap(&mut tree, 0x1_1000, PageSize::Size4K).unwrap();
            assert_eq!(old.frame(), PhysAddr::new(0x1_1000));
            assert_eq!(translate(&tree, 0x1_1000), None);
            assert_eq!(translate(&tree, 0x1_0000), Some((0x1_0000, PageSize::Size4K)));
            assert_eq!(translate(&tree, 0x1_2000), Some((0x1_2000, PageSize::Size4K)));
            assert_eq!(
                unmap(&mut tree, 0x1_1000, PageSize::Size4K),
                Err(MapError::NotMapped)
            );
            assert_eq!(
                unmap(&mut tree, 0, PageSize::Size2M),
                Err(MapError::SmallerPages)
            );
        }

        fn protect_keeps_the_frame() {
            let mut tables = StaticTables::new(&POOL);
            let mut tree = tables.new_tree(Mode::Sv39);
            let size_2m = PageSize::Size2M;
            map(&mut tree, 0x20_0000, 0x60_0000, size_2m, KERNEL_RW, &mut tables).unwrap();
            let read_only = Pte::R.union(Pte::G).union(Pte::A);
            let old = protect(&mut tree, 0x20_0000, size_2m, read_only).unwrap();
            assert!(old.contains(Pte::W));
            let (pa, _, pte) = tree.translate(VirtAddr::new(0x20_0000)).unwrap();
            assert_eq!(pa, PhysAddr::new(0x60_0000));
            assert!(!pte.contains(Pte::W));
            assert_eq!(
                protect(&mut tree, 0x20_0000, PageSize::Size4K, read_only),
                Err(MapError::InLargePage)
            );
        }

        fn split_keeps_every_translation() {
            let mut tables = StaticTables::new(&POOL);
            let mut tree = tables.new_tree(Mode::Sv39);
            let base = 0x4000_0000;
            let frame = 0x8000_0000;
            map(&mut tree, base, frame, PageSize::Size1G, USER_RX, &mut tables).unwrap();
            let split = |tree: &mut PageTable, tables: &mut StaticTables, offset| {
                tree.split(VirtAddr::new(base + offset), tables)
            };
            assert_eq!(split(&mut tree, &mut tables, 0x1234_5678), Ok(PageSize::Size2M));
            assert_eq!(split(&mut tree, &mut tables, 0x3000_0000), Ok(PageSize::Size4K));
            assert_eq!(split(&mut tree, &mut tables, 0x3000_0000), Err(MapError::BadSize));
            for offset in [0, 0x1234_5678, 0x2f_ffff, 0x3000_0000, 0x3fff_ffff] {
                let (pa, _, pte) = tree.translate(VirtAddr::new(base + offset)).unwrap();
                assert_eq!(pa, PhysAddr::new(frame + offset));
                assert!(pte.contains(USER_RX));
            }
            assert_eq!(
                translate(&tree, base + 0x3000_1abc),
                Some((frame + 0x3000_1abc, PageSize::Size4K))
            );
            assert_eq!(
                translate(&tree, base + 0x3020_0000),
                Some((frame + 0x3020_0000, PageSize::Size2M))
            );
        }

        fn running_out_of_tables() {
            // Only a root: a 4 KiB page under Sv39 needs two more tables.
            let mut tables = StaticTables::new(&POOL[..1]);
            let mut tree = tables.new_tree(Mode::Sv39);
            assert_eq!(
                map(&mut tree, 0x1000, 0, PageSize::Size4K, KERNEL_RW, &mut tables),
                Err(MapError::NoMemory)
            );
            assert_eq!(translate(&tree, 0x1000), None);
        }

        fn max_new_tables_is_enough() {
            for mode in [Mode::Sv39, Mode::Sv48, Mode::Sv57] {
                for level in 0..mode.levels() {
                    let size = PageSize::at_level(level);
                    // Exactly enough: a root, and the worst case for an empty tree.
                    let mut tables = StaticTables::new(&POOL);
                    let mut tree = tables.new_tree(mode);
                    let needed = tree.max_new_tables(size);
                    tables.pool = &POOL[..1 + needed];
                    map(&mut tree, 0, 0, size, KERNEL_RW, &mut tables).unwrap();
                    assert_eq!(tables.next, 1 + needed);
                }
            }
        }

        fn map_in_the_kernel_tree() {
            // A page reached two ways: as a static in the image, and through a new mapping in the
            // kernel map.
            static PAGE: Table = Table::new();
            PAGE.0[0].store(0x1234, Ordering::Relaxed);
            let _ = (&raw const PAGE).expose_provenance();

            let info = mmu::info();
            let mut tables = StaticTables::new(&LIVE_POOL);
            // SAFETY: The root is the kernel's own, which the direct map reaches. Nothing else
            // changes the kernel map's part of it yet.
            let mut tree = unsafe { PageTable::from_root(info.root_ptable, info.paging_mode) };
            let va = mmu::kmap_range().start;
            let size = PageSize::Size4K;
            // SAFETY: The kernel map is empty, and the page is a static of the test's, which
            // nothing else uses.
            unsafe { tree.map(va, image_phys(&PAGE), size, KERNEL_RW, &mut tables) }.unwrap();
            mmu::flush_local(va);

            let mapped = core::ptr::with_exposed_provenance::<AtomicU64>(va.as_usize());
            // SAFETY: `va` maps `PAGE`, whose first entry is an atomic.
            let mapped = unsafe { &*mapped };
            assert_eq!(mapped.load(Ordering::Relaxed), 0x1234);
            mapped.store(0x5678, Ordering::Relaxed);
            assert_eq!(PAGE.0[0].load(Ordering::Relaxed), 0x5678);

            // SAFETY: Nothing uses the mapping after this.
            unsafe { tree.unmap(va, size) }.unwrap();
            mmu::flush_local(va);
            assert!(tree.translate(va).is_none());
        }
    }
}
