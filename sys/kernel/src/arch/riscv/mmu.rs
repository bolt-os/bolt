// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! The kernel's address space: its layout, the direct map of physical memory, and the paging
//! state `_start` sets up. The page-table format and the code that walks and changes tables are
//! in [`table`].

mod table;

pub use table::{
    MapError, PTABLE_SHIFT, PTE_PPN_SHIFT, PageSize, PageTable, Pbmt, Pte, TABLE_ENTRIES, Table,
    TableAlloc,
};

use core::alloc::AllocError;
use core::arch::asm;
use core::ops::Range;
use core::ptr;

use crate::{
    arch::riscv::csr::Mode,
    kern::console::println,
    vm::{PhysAddr, VirtAddr},
};

/// log2 of the size of a base page.
pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_SIZE: usize = 1 << PAGE_SHIFT;
pub const PAGE_OFFSET_MASK: usize = PAGE_SIZE - 1;

/// The kernel image's virtual address: the base of the top 1 GiB, the
/// range a level-2 table's entries cover. The kernel's level-2 table is
/// linked in the last entry of the table above it, and that one in the last
/// entry of the one above, up to the root, so this is the same address in
/// every mode.
pub const KERNEL_START: usize = 0usize.wrapping_sub(PageSize::Size1G.bytes());

/// The lowest user address. Page 0 is never mapped, so a null pointer always faults.
pub const USER_START: VirtAddr = VirtAddr::new(PAGE_SIZE);

/// The start of the kernel map ([`kmap_range`]) under Sv48 and Sv57: the base of the last
/// 512 GiB, which one level-3 table covers. Its last entry is the image's level-2 table, and the
/// kernel map is the other 511 GiB.
pub const KMAP_START: VirtAddr = VirtAddr::new(0usize.wrapping_sub(PageSize::Size512G.bytes()));
/// As [`KMAP_START`], under Sv39: root entries 447 to 510 (64 GiB), between the direct map and the
/// image. Under Sv39 the root is the level-3 table, so these are root entries.
pub const KMAP_START_SV39: VirtAddr =
    VirtAddr::new(KERNEL_START - (DMAP_END_ENTRY - DMAP_END_ENTRY_SV39) * PageSize::Size1G.bytes());
/// The end of the kernel map in every mode: the image follows it.
pub const KMAP_END: VirtAddr = VirtAddr::new(KERNEL_START);

// Under Sv39, the kernel map starts where the direct map ends.
const _: () = {
    let sv39_upper_half = 0usize.wrapping_sub(1 << (Mode::Sv39.virt_addr_bits() - 1));
    let sv39_dmap_size = (DMAP_END_ENTRY_SV39 - DMAP_FIRST_ENTRY) << Mode::Sv39.max_page_shift();
    assert!(sv39_upper_half + sv39_dmap_size == KMAP_START_SV39.as_usize());
};

/// The root-table entry the direct map starts at, the bottom of the upper half. It maps physical
/// memory from 0, a root leaf to an entry.
pub(super) const DMAP_FIRST_ENTRY: usize = 256;
/// The root-table entry the direct map ends before: entry 511 is the kernel's.
pub(super) const DMAP_END_ENTRY: usize = 511;
/// As [`DMAP_END_ENTRY`], under Sv39.
pub(super) const DMAP_END_ENTRY_SV39: usize = 447;

/// The kernel's address space, as `_start` set it up. `_start` fills it in
/// before paging, through its physical address.
pub(super) struct MmuInfo {
    /// The physical address the image was loaded at.
    pub(super) kern_paddr: PhysAddr,
    /// What turns a physical address in the image into its virtual address:
    /// `KERNEL_START - kern_paddr`, added to it.
    pub(super) kern_vmoffset: usize,
    /// The direct map's base: physical address `p` is at `dmap_offset + p`.
    pub(super) dmap_offset: VirtAddr,
    /// The root page table's physical address.
    pub(super) root_ptable: PhysAddr,
    /// The paging mode in use. Its initial value is a cap: `_start` uses the
    /// largest mode the hart supports, but none larger than this.
    pub(super) paging_mode: Mode,
    /// The size of a leaf in the root table, which is the direct map's page
    /// size: 1 GiB under Sv39, 512 GiB under Sv48, 256 TiB under Sv57.
    pub(super) max_page_size: usize,
}

/// The kernel's address space. It's in `.data`, not `.bss`, for the initial
/// `paging_mode`, which `_start` reads as the cap on the mode.
///
/// Only `_start` writes it, before `_vmstart`; everything else reads it
/// through [`info`].
pub(super) static mut MMU_INFO: MmuInfo = MmuInfo {
    kern_paddr: PhysAddr::new(0),
    kern_vmoffset: 0,
    dmap_offset: VirtAddr::new(0),
    root_ptable: PhysAddr::new(0),
    paging_mode: Mode::Sv48,
    max_page_size: 0,
};

/// The kernel's address space, as `_start` set it up.
#[expect(
    clippy::deref_addrof,
    reason = "its suggestion, `&MMU_INFO`, is a reference to a `static mut`, which is denied"
)]
pub(super) fn info() -> &'static MmuInfo {
    // SAFETY: `_start` is done writing `MMU_INFO` before any Rust code that
    // could call this runs, and nothing writes it again.
    unsafe { &*(&raw const MMU_INFO) }
}

/// Finishes what `_start` set up, and reports it.
///
/// It remaps the image with each part's own permissions (see `remap_image`). It allocates nothing,
/// so it can come before the page allocator.
pub fn bootstrap() {
    remap_image();

    let info = info();
    let dmap = info.dmap_offset.as_usize();
    let image = kernel_image();
    let user = user_range();
    let kmap = kmap_range();
    debug_assert_eq!(
        dmap,
        0usize.wrapping_sub(1 << (info.paging_mode.virt_addr_bits() - 1)),
        "the direct map isn't at the bottom of the upper half"
    );
    println!(
        "mmu: {:?}, root table at {:#x}",
        info.paging_mode,
        info.root_ptable.as_usize()
    );
    println!(
        "mmu: direct map {:#x}-{:#x}, physical 0-{:#x}",
        dmap,
        dmap + dmap_end().as_usize(),
        dmap_end().as_usize()
    );
    println!(
        "mmu: user {:#x}-{:#x}, kernel map {:#x}-{:#x}",
        user.start.as_usize(),
        user.end.as_usize(),
        kmap.start.as_usize(),
        kmap.end.as_usize()
    );
    println!(
        "mmu: kernel image at {:#x}-{:#x}",
        image.start.as_usize(),
        image.end.as_usize()
    );
}

// The image's parts, which the linker script starts on pages (see linker.ld).
unsafe extern "C" {
    static __image_start: u8;
    static __text_end: u8;
    static __rodata_end: u8;
    static __boot_stack_guard: u8;
    static __image_ptables_start: u8;
    static __image_ptables_end: u8;
    static __image_end: u8;
}

/// Remaps the image in 4 KiB pages, each part with only the permissions it needs.
///
/// `_start` maps the image, and the rest of its last 2 MiB page, readable, writable and executable
/// in 2 MiB pages. This splits those pages with the tables the linker script sets aside, then maps
/// the code read and execute, the read-only data read-only, and the rest read and write. The
/// read-only data includes the RELRO sections, which `_start` has already relocated. The guard
/// page below the boot stack and everything past the image are left unmapped.
fn remap_image() {
    const CODE: Pte = Pte::R.union(Pte::X).union(Pte::G).union(Pte::A);
    const READ_ONLY: Pte = Pte::R.union(Pte::G).union(Pte::A);
    const WRITABLE: Pte = Pte::R
        .union(Pte::W)
        .union(Pte::G)
        .union(Pte::A)
        .union(Pte::D);

    let image_start = (&raw const __image_start).addr();
    let text_end = (&raw const __text_end).addr();
    let rodata_end = (&raw const __rodata_end).addr();
    let stack_guard = (&raw const __boot_stack_guard).addr();
    let image_end = (&raw const __image_end).addr();
    let mapped_end = image_end.next_multiple_of(PageSize::Size2M.bytes());

    let info = info();
    // SAFETY: The root is the kernel's own, and every table below it is in the image, which the
    // direct map covers. Only this hart runs yet, and nothing else changes the tree.
    let mut tree = unsafe { PageTable::from_root(info.root_ptable, info.paging_mode) };
    let mut tables = ImageTables {
        next: image_to_phys(&raw const __image_ptables_start),
        end: image_to_phys(&raw const __image_ptables_end),
    };

    for va in (image_start..mapped_end).step_by(PageSize::Size2M.bytes()) {
        tree.split(VirtAddr::new(va), &mut tables)
            .expect("can't split the image's 2 MiB pages");
    }

    for va in (image_start..mapped_end).step_by(PAGE_SIZE) {
        let page = VirtAddr::new(va);
        let flags = if va < text_end {
            Some(CODE)
        } else if va < rodata_end {
            Some(READ_ONLY)
        } else if va == stack_guard || va >= image_end {
            None
        } else {
            Some(WRITABLE)
        };
        // SAFETY: Each page keeps its frame, and loses only what nothing uses: no code writes
        // the image's code or read-only data, the RELRO sections included, once `_start` has
        // relocated them; nothing executes data; and nothing reaches the guard page or past the
        // image's end.
        let result = unsafe {
            match flags {
                Some(flags) => tree.protect(page, PageSize::Size4K, flags),
                None => tree.unmap(page, PageSize::Size4K),
            }
        };
        result.expect("can't remap the image");
    }

    flush_local_all();
}

/// The tables the linker script sets aside at the end of the image, for [`remap_image`].
struct ImageTables {
    next: PhysAddr,
    end: PhysAddr,
}

// SAFETY: The tables are in `.bss`, which `_start` clears, and in the image, which the direct
// map covers; each is handed out once, and nothing else uses them.
unsafe impl TableAlloc for ImageTables {
    fn alloc_table(&mut self) -> Result<PhysAddr, AllocError> {
        if self.next >= self.end {
            return Err(AllocError);
        }
        let table = self.next;
        self.next = self.next + PAGE_SIZE;
        Ok(table)
    }
}

/// The physical address of `ptr`, a pointer into the image.
pub(super) fn image_to_phys<T>(ptr: *const T) -> PhysAddr {
    PhysAddr::new(ptr.addr().wrapping_sub(info().kern_vmoffset))
}

/// User space: from [`USER_START`] to the top of the lower half, which depends on the mode.
pub fn user_range() -> Range<VirtAddr> {
    USER_START..VirtAddr::new(1 << (info().paging_mode.virt_addr_bits() - 1))
}

/// The kernel map: the kernel's managed virtual address space, and the only part of the kernel's
/// half that `vm` sees. Every kernel mapping made after boot goes in it. The image and the direct
/// map, which `_start` maps, are this module's alone.
pub fn kmap_range() -> Range<VirtAddr> {
    let start = match info().paging_mode {
        Mode::Sv39 => KMAP_START_SV39,
        _ => KMAP_START,
    };
    start..KMAP_END
}

/// Flushes this hart's TLB entries for `va`, in every address space, after its mapping in a
/// tree this hart uses changed. Other harts aren't told.
pub fn flush_local(va: VirtAddr) {
    // SAFETY: `sfence.vma` only drops cached translations and orders page-table accesses; the
    // next access walks the tables again.
    unsafe { asm!("sfence.vma {}, zero", in(reg) va.as_usize(), options(nostack)) };
}

/// Flushes this hart's whole TLB, after mappings in a tree this hart uses changed. Other harts
/// aren't told.
pub fn flush_local_all() {
    // SAFETY: As for `flush_local`.
    unsafe { asm!("sfence.vma zero, zero", options(nostack)) };
}

/// The end of the physical memory the direct map covers: every address below it has a pointer,
/// from [`phys_to_ptr`].
pub fn dmap_end() -> PhysAddr {
    let info = info();
    let end_entry = match info.paging_mode {
        Mode::Sv39 => DMAP_END_ENTRY_SV39,
        _ => DMAP_END_ENTRY,
    };
    PhysAddr::new((end_entry - DMAP_FIRST_ENTRY) * info.max_page_size)
}

/// A pointer to physical address `pa`, through the direct map.
///
/// `pa` must be below [`dmap_end`]; that's checked only in debug builds.
pub fn phys_to_ptr<T>(pa: PhysAddr) -> *mut T {
    debug_assert!(
        pa < dmap_end(),
        "{:#x} is past the direct map",
        pa.as_usize()
    );
    ptr::with_exposed_provenance_mut(info().dmap_offset.as_usize() + pa.as_usize())
}

/// The physical address `ptr` points to, if it's a pointer into the direct map. Other kernel
/// addresses need a page-table walk.
pub fn ptr_to_phys<T>(ptr: *const T) -> Option<PhysAddr> {
    let offset = ptr.addr().checked_sub(info().dmap_offset.as_usize())?;
    (offset < dmap_end().as_usize()).then(|| PhysAddr::new(offset))
}

/// The physical memory the kernel image is mapped from, `.bss` included.
///
/// The linker script ends the image on a page. [`bootstrap`] unmaps the rest of the last 2 MiB
/// page `_start` mapped it in, so that memory is free for the page allocator.
pub fn kernel_image() -> Range<PhysAddr> {
    let size = (&raw const __image_end).addr() - (&raw const __image_start).addr();
    let start = info().kern_paddr;
    start..start + size
}

#[cfg(ktest)]
mod tests {
    use super::*;
    use crate::kern::ktest::ktest;

    unsafe extern "C" {
        static __ktest_start: u8;
    }

    /// The kernel's own tree, to look things up in.
    fn kernel_tree() -> PageTable {
        let info = info();
        // SAFETY: The root is the kernel's own, in the direct map. The tests only translate
        // through it.
        unsafe { PageTable::from_root(info.root_ptable, info.paging_mode) }
    }

    /// The entry of the 4 KiB page that maps `ptr`, or `None` if it isn't mapped.
    fn entry<T>(tree: &PageTable, ptr: *const T) -> Option<Pte> {
        let (pa, size, pte) = tree.translate(VirtAddr::new(ptr.addr()))?;
        assert_eq!(
            size,
            PageSize::Size4K,
            "the image is still mapped in large pages"
        );
        assert_eq!(pa, image_to_phys(ptr));
        Some(pte)
    }

    ktest! {
        fn image_parts_have_their_permissions() {
            let tree = kernel_tree();
            let code = entry(&tree, &raw const __image_start).unwrap();
            assert!(code.contains(Pte::R.union(Pte::X)) && !code.contains(Pte::W));
            let read_only = entry(&tree, &raw const __text_end).unwrap();
            assert!(read_only.contains(Pte::R) && !read_only.intersects(Pte::W.union(Pte::X)));
            // `.ktest` is RELRO: written by the relocations, then read-only.
            let relro = entry(&tree, &raw const __ktest_start).unwrap();
            assert!(relro.contains(Pte::R) && !relro.intersects(Pte::W.union(Pte::X)));
            let writable = entry(&tree, &raw const MMU_INFO).unwrap();
            assert!(writable.contains(Pte::R.union(Pte::W)) && !writable.contains(Pte::X));
        }

        fn guard_page_and_past_the_image_are_unmapped() {
            let tree = kernel_tree();
            let guard = &raw const __boot_stack_guard;
            assert_eq!(entry(&tree, guard), None);
            assert!(entry(&tree, guard.wrapping_add(PAGE_SIZE)).is_some());
            assert_eq!(entry(&tree, &raw const __image_end), None);
            assert!(entry(&tree, (&raw const __image_end).wrapping_sub(1)).is_some());
        }
    }
}
