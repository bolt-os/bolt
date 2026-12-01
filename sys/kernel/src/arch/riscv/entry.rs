// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! The kernel's entry point.
//!
//! SBI firmware jumps to `_start` in S-mode with the MMU off, `a0` holding
//! the hart's ID and `a1` the physical address of the device tree. The kernel
//! is a static PIE linked at 0, and runs wherever the firmware loaded it:
//! until it has relocated itself, only pc-relative addressing works.
//!
//! `_start`, in order:
//!
//! 1. clears `.bss` and records what it knows in [`BOOTINFO`] and
//!    [`MMU_INFO`];
//! 2. finds the largest paging mode the hart supports, up to the cap in
//!    `MMU_INFO.paging_mode`, with [`check_paging_mode`];
//! 3. builds the boot page tables: the kernel image, and the direct map of
//!    physical memory;
//! 4. turns paging on, with `stvec` pointing at `_vmstart`'s higher-half
//!    address. The next instruction fetch, at the image's physical address,
//!    isn't mapped, so it faults straight into `_vmstart`, and the load
//!    address never needs a mapping of its own;
//! 5. applies the kernel's relocations with [`relocate`], for the addresses
//!    it now runs at;
//! 6. calls [`startup`], the first Rust code that can use the whole language.
//!
//! If a step fails, `_start` spins at `.Lfail` with a [`BootError`] in `a0`.
//!
//! # Address space
//!
//! The kernel image is mapped at [`KERNEL_START`], the top 1 GiB, in 2 MiB
//! pages, so it must be loaded at a 2 MiB-aligned address. The direct map
//! covers physical memory from 0 in the root table's largest pages, from the
//! bottom of the upper half: entries 256 to 446 of the root under Sv39
//! (191 GiB), and 256 to 510 under Sv48 and Sv57. Entry 511 is always the
//! kernel's. Below the image is the kernel map, the kernel's managed virtual
//! address space, which `_start` leaves empty: root entries 447 to 510 under
//! Sv39, and the 511 GiB below the image under Sv48 and Sv57 (see
//! [`mmu::kmap_range`]).
//!
//! # Registers
//!
//! Across the blocks of `_start`, `s10` holds `BOOTINFO`'s physical address
//! and `s11` `MMU_INFO`'s; the other registers are scratch. Both are good
//! only until `_vmstart`, after which physical addresses aren't mapped.
//!
//! `gp` and `tp` are 0 until `_vmstart`, which points them at the boot CPU's
//! [`Cpu`] and the first thread, [`CPU0`] and [`THREAD0`], for the rest of
//! the kernel.

use core::arch::{global_asm, naked_asm};
use core::mem::offset_of;

use elf::{DynTag, Rela, RelocKind};
use fdt::Fdt;

use super::csr::{Mode, Satp, Sstatus};
use super::mmu::{
    self, DMAP_END_ENTRY, DMAP_END_ENTRY_SV39, DMAP_FIRST_ENTRY, KERNEL_START, MMU_INFO, MmuInfo,
    PAGE_SHIFT, PTE_PPN_SHIFT, PageSize, Pte,
};
use super::sbi;
use crate::arch::riscv::mmu::PAGE_SIZE;
use crate::kern::console::println;
use crate::kern::cpu::{self, CPU0, Cpu};
use crate::kern::thread::THREAD0;
use crate::vm::{self, PhysAddr};

/// What `_start` was handed by the firmware, for the kernel to take over
/// from. `_start` fills it in before paging, through its physical address, and
/// [`startup`] reads it through its virtual one. What it set up for paging is
/// in [`MMU_INFO`].
#[repr(C)]
struct BootInfo {
    /// The hart `_start` ran on.
    hartid: usize,
    /// The device tree's physical address, from the firmware.
    dtb_paddr: usize,
}

/// The boot information. It's in `.bss`, so it's written only after `_start`
/// clears that.
static mut BOOTINFO: BootInfo = BootInfo {
    hartid: 0,
    dtb_paddr: 0,
};

// `_start` reads and writes `MmuInfo::paging_mode` a byte at a time.
const _: () = assert!(size_of::<Mode>() == 1);

/// Why `_start` gave up: the code in `a0` when it spins at `.Lfail`, where a
/// debugger or QEMU's monitor (`info registers`) can read it. Each failure has
/// a code of its own. 0 is never one, since `relocate` returns 0 on success.
#[repr(isize)]
#[derive(Clone, Copy)]
enum BootError {
    /// A trap before paging was on, at `.Learly_trap`: `scause`, `sepc` and
    /// `stval` say what it was.
    EarlyTrap = 1,
    /// `check_paging_mode` faulted while a mode was on.
    ProbeFault = 2,
    /// `check_paging_mode` doesn't lie within one root-table leaf, so the
    /// probe can't map it.
    ProbeSpansLeaf = 3,
    /// The hart supports none of Sv39, Sv48 and Sv57.
    NoPagingMode = 4,
    /// Writing `satp` didn't fault into `_vmstart`: the mode didn't take, or
    /// the next instruction was mapped after all.
    SatpNoFault = 5,
    /// The dynamic table has `DT_RELA` but no `DT_RELASZ`.
    RelaNoSize = 6,
    /// A relocation of a type `relocate` doesn't apply.
    UnknownReloc = 7,
    /// An `R_RISCV_IRELATIVE` relocation, which `relocate` doesn't apply yet.
    IrelativeUnsupported = 8,
    /// `startup` returned.
    StartupReturned = 9,
    /// The image isn't loaded at a 2 MiB-aligned address, so it can't be mapped in 2 MiB pages.
    MisalignedImage = 10,
}

// The boot page tables. Each is named for its level, counting from 1 at the
// table of 4 KiB pages (the privileged spec counts from 0, so lN is its level
// N - 1):
//
//  l1  scratch for check_paging_mode's probe, while the others are empty
//  l2  the kernel image, in 2 MiB pages; covers the top 1 GiB
//  l3  1 GiB entries; Sv39's root
//  l4  512 GiB entries; Sv48's root
//  l5  256 TiB entries; Sv57's root
//
// Each of l2 to l4 is linked in entry 511 of the next, so whichever is the
// root, the kernel is at the top of the address space. l3, l4 and l5 must stay
// consecutive, in that order: the root is l3 + (mode - Sv39) * 4096.
global_asm!(
    r#"
    .pushsection .bss.boot_ptables, "aw", @nobits
    .p2align 12
    boot_ptable_l1:     .space {page_size}
    boot_ptable_l2:     .space {page_size}
    boot_ptable_l3:     .space {page_size}
    boot_ptable_l4:     .space {page_size}
    boot_ptable_l5:     .space {page_size}
    .popsection
    "#,

    page_size = const PAGE_SIZE,
);

/// The kernel's entry point, from SBI firmware; see the [module
/// documentation](self) for what it does.
///
/// # Safety
///
/// Only the firmware calls it: once, on the boot hart, in S-mode with the MMU
/// off, with the hart's ID in `a0` and the device tree's physical address in
/// `a1`.
#[unsafe(naked)]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
unsafe extern "C" fn _start() -> ! {
    naked_asm!(
        // The firmware makes no promises about the state of most registers,
        // so set things up minimally before anything.
        r#"
            csrw        sie, zero
            li          t0, {sstatus_clear}
            csrc        sstatus, t0
            csrw        sscratch, zero
        "#,
        // In the kernel, `gp` is the current CPU and `tp` the current thread.
        // They're set at `_vmstart`, once the kernel runs at the addresses it
        // was linked for; until then, nothing may use them, and they're 0
        // rather than whatever the firmware left.
        r#"
            mv          gp, zero
            mv          tp, zero

            lla         t0, .Learly_trap
            csrw        stvec, t0

            lla         sp, __boot_stack_pointer
        "#,
        // Clear the .bss segment.
        // The linker script ensures it is aligned to 8 bytes.
        r#"
            lla         t0, __bss_start
            lla         t1, __bss_end
        1:  sd          zero, (t0)
            addi        t0, t0, 8
            bltu        t0, t1, 1b
        "#,
        // Store the boot info. From here until `_vmstart`, `s10` holds
        // `BOOTINFO`'s physical address and `s11` `MMU_INFO`'s.
        r#"
            lla         s10, {bootinfo}
            lla         s11, {mmu_info}

            sd          a0, {bootinfo_hartid}(s10)
            sd          a1, {bootinfo_dtb_paddr}(s10)
            lla         t1, __image_start
            sd          t1, {mmu_kern_paddr}(s11)
            li          t2, {kernel_start}
            sub         t1, t2, t1
            sd          t1, {mmu_kern_vmoffset}(s11)
        "#,
        // The image is mapped in 2 MiB pages, which must be aligned.
        r#"
            lla         t1, __image_start
            li          t2, {page_size_2m} - 1
            and         t1, t1, t2
            li          a0, {err_misaligned_image}
            bnez        t1, .Lfail
        "#,
        // Determine the maximum paging mode supported by the CPU.
        // We try each paging mode, from Sv57 to Sv39, until one is successful.
        // `MMU_INFO.paging_mode` can impose a maximum paging mode.
        // This must come before the page tables are built: the probe borrows
        // an entry of `boot_ptable_l1`, and the others must still be empty.
        r#"
        .macro ckpgmode mode, shift
            li          s0, \mode
            mv          a0, s0
            li          a1, \shift
            call        {check_paging_mode}
            beqz        a0, 1f
            li          t0, 1
            bne         a0, t0, .Lfail
        .endm
            ckpgmode    {satp_mode_sv57}, {page_shift_sv57}
            ckpgmode    {satp_mode_sv48}, {page_shift_sv48}
            ckpgmode    {satp_mode_sv39}, {page_shift_sv39}
            li          a0, {err_no_paging_mode}
            j           .Lfail
        1:  lbu         t0, {mmu_paging_mode}(s11)
            bgtu        s0, t0, 2f
            sb          s0, {mmu_paging_mode}(s11)
        2:
        "#,
        // Calculate the offset of the direct map, now that we know the paging mode:
        // the bottom of the upper half, ~0 << (38 + (paging_mode - Sv39) * 9).
        r#"
            lbu         t0, {mmu_paging_mode}(s11)
            addi        t0, t0, -{satp_mode_sv39}
            li          t1, 9
            mul         t1, t0, t1
            addi        t1, t1, 38
            li          t2, ~0
            sll         t2, t2, t1
            sd          t2, {mmu_dmap_offset}(s11)
        "#,
        // Same for the root page table, l3 + (paging_mode - Sv39) * 4096, and the
        // size of its leaves, 1 << (12 + 9 * (paging_mode - Sv39 + 2)), which is
        // the direct map's page size.
        r#"
            lbu         t0, {mmu_paging_mode}(s11)
            addi        t0, t0, -{satp_mode_sv39}
            li          t1, {page_shift}
            addi        t2, t0, 2
            li          t3, 9
            mul         t2, t2, t3
            add         t1, t1, t2
            li          t4, 1
            sll         t4, t4, t1
            sd          t4, {mmu_max_page_size}(s11)
            lla         t5, boot_ptable_l3
            slli        t1, t0, {page_shift}
            add         t5, t5, t1
            sd          t5, {mmu_root_ptable}(s11)
        "#,
        // Regardless of the chosen paging mode, the kernel page table is linked
        // in entry 511 of its parent, which is linked in entry 511 of its parent,
        // and so on. We can create all of those links now, and select the root later.
        r#"
            li          t0, 8 * 511
        .macro linkptable table, parent
            lla         t1, \parent
            add         t1, t1, t0
            lla         t2, \table
            srli        t2, t2, {page_shift} - {pte_ppn_shift}
            ori         t2, t2, {pte_link_flags}
            sd          t2, (t1)
        .endm
            linkptable  boot_ptable_l4, boot_ptable_l5
            linkptable  boot_ptable_l3, boot_ptable_l4
            linkptable  boot_ptable_l2, boot_ptable_l3
        "#,
        // The kernel is always mapped in a single level-2 page table, representing the top 1GiB
        // of the address space, in 2 MiB pages.
        r#"
            li          t0, {pte_map_flags}
            lla         t1, __image_start
            lla         t2, __image_end
            li          t3, {page_size_2m}
            lla         t4, boot_ptable_l2
        1:  srli        t5, t1, {page_shift} - {pte_ppn_shift}
            or          t5, t5, t0
            sd          t5, (t4)
            add         t1, t1, t3
            addi        t4, t4, 8
            bltu        t1, t2, 1b
        "#,
        // Create the direct map: physical memory from 0, in the root's largest
        // pages, in entries 256 to 446 of the root under Sv39 and 256 to 510
        // otherwise. Entry 511 is the kernel's.
        r#"
            ld          t6, {mmu_root_ptable}(s11)
            li          t1, 8 * {dmap_first_entry}
            add         t0, t6, t1
            li          t1, 8 * {dmap_end_entry}
            lbu         t2, {mmu_paging_mode}(s11)
            addi        t2, t2, -{satp_mode_sv39}
            bgtz        t2, 1f
            li          t1, 8 * {dmap_end_entry_sv39}
        1:  add         t1, t6, t1
            ld          t2, {mmu_max_page_size}(s11)
            li          t3, 0
            li          t4, {pte_dmap_flags}
        2:  srli        t5, t3, {page_shift} - {pte_ppn_shift}
            or          t5, t5, t4
            sd          t5, (t0)
            addi        t0, t0, 8
            add         t3, t3, t2
            bltu        t0, t1, 2b
        "#,
        // Load `satp` to enable paging. The code is only mapped in the higher half, so we load
        // `stvec` with the address in the higher half we want to jump to.
        // Immediately after loading `satp` we hit a page fault that takes us where we want to be.
        // The `sfence.vma` orders the page-table stores before the walks that follow, and drops
        // the probe's translation, which used the same ASID.
        r#"
            lla         t0, _vmstart
            ld          t1, {mmu_kern_vmoffset}(s11)
            add         t0, t1, t0
            csrw        stvec, t0

            ld          t0, {mmu_root_ptable}(s11)
            srli        t0, t0, {page_shift}
            lbu         t1, {mmu_paging_mode}(s11)
            slli        t1, t1, {satp_mode_shift}
            or          t0, t0, t1
            sfence.vma  zero, zero
            csrw        satp, t0
            li          a0, {err_satp_no_fault}
            j           .Lfail
        "#,
        // Now we are executing in the higher half.
        // All addresses must be reloaded.
        //
        // The boot stack is `THREAD0`'s kernel stack, and this CPU is `CPU0`,
        // running `THREAD0`. Both must be in place before `stvec` points at
        // the trap handler, which relies on them.
        r#"
        .p2align 2
        _vmstart:
            lla         sp, __boot_stack_pointer
            lla         gp, {cpu0}
            lla         tp, {thread0}
            sd          sp, {cpu_kstackp}(gp)
            lla         t0, trap_handler
            csrw        stvec, t0
        "#,
        // Set up an initial frame pointer so backtraces have a stopping point.
        r#"
            mv          ra, zero
            mv          fp, zero
            addi        sp, sp, -16
            sd          fp, 0(sp)
            sd          ra, 8(sp)
            addi        fp, sp, 16
        "#,
        // Perform relocations.
        r#"
            lla         a0, __image_start
            lla         a1, _DYNAMIC
            call        {relocate}
            bnez        a0, .Lfail
        "#,
        // Call into Rust, with `BOOTINFO`'s virtual address. `startup()` should never
        // return, but if it does execution goes to `.Lfail` as an error.
        r#"
            lla         a0, {bootinfo}
            call        {startup}
            li          a0, {err_startup_returned}
            j           .Lfail
        "#,

        // Failure: spin with a `BootError` in `a0`. Until paging is on, traps
        // come to `.Learly_trap`, which gives them a code of their own.
        r#"
        .p2align 2
        .Learly_trap:
            li          a0, {err_early_trap}
        .Lfail:
        1:  wfi
            j           1b
        "#,

        bootinfo = sym BOOTINFO,
        bootinfo_hartid = const offset_of!(BootInfo, hartid),
        bootinfo_dtb_paddr = const offset_of!(BootInfo, dtb_paddr),
        mmu_info = sym MMU_INFO,
        mmu_kern_paddr = const offset_of!(MmuInfo, kern_paddr),
        mmu_kern_vmoffset = const offset_of!(MmuInfo, kern_vmoffset),
        mmu_dmap_offset = const offset_of!(MmuInfo, dmap_offset),
        mmu_root_ptable = const offset_of!(MmuInfo, root_ptable),
        mmu_paging_mode = const offset_of!(MmuInfo, paging_mode),
        mmu_max_page_size = const offset_of!(MmuInfo, max_page_size),
        err_early_trap = const BootError::EarlyTrap as isize,
        err_no_paging_mode = const BootError::NoPagingMode as isize,
        err_satp_no_fault = const BootError::SatpNoFault as isize,
        err_startup_returned = const BootError::StartupReturned as isize,
        err_misaligned_image = const BootError::MisalignedImage as isize,
        dmap_first_entry = const DMAP_FIRST_ENTRY,
        dmap_end_entry = const DMAP_END_ENTRY,
        dmap_end_entry_sv39 = const DMAP_END_ENTRY_SV39,
        // Interrupts off, no access to user memory, and the floating-point
        // and vector units off, so any use of them traps.
        sstatus_clear = const Sstatus::SIE
            .union(Sstatus::SUM)
            .union(Sstatus::MXR)
            .union(Sstatus::fs_mask())
            .union(Sstatus::vs_mask())
            .bits(),
        // The kernel's own mappings: global, and A and D set up front, so
        // hardware never has to update them.
        pte_map_flags = const Pte::V
            .union(Pte::R)
            .union(Pte::W)
            .union(Pte::X)
            .union(Pte::G)
            .union(Pte::A)
            .union(Pte::D)
            .bits(),
        // The direct map of physical memory: as the kernel's mappings, but
        // never executable, so a stray write through it can't become code.
        pte_dmap_flags = const Pte::V
            .union(Pte::R)
            .union(Pte::W)
            .union(Pte::G)
            .union(Pte::A)
            .union(Pte::D)
            .bits(),
        // A link to the next table. A, D and U are reserved in links.
        pte_link_flags = const Pte::V.union(Pte::G).bits(),
        page_shift = const PAGE_SHIFT,
        pte_ppn_shift = const PTE_PPN_SHIFT,
        page_size_2m = const PageSize::Size2M.bytes(),
        kernel_start = const KERNEL_START,
        satp_mode_shift = const Satp::MODE_SHIFT,
        satp_mode_sv39 = const Mode::Sv39.bits(),
        satp_mode_sv48 = const Mode::Sv48.bits(),
        satp_mode_sv57 = const Mode::Sv57.bits(),
        page_shift_sv39 = const Mode::Sv39.max_page_shift(),
        page_shift_sv48 = const Mode::Sv48.max_page_shift(),
        page_shift_sv57 = const Mode::Sv57.max_page_shift(),
        cpu_kstackp = const offset_of!(Cpu, kstackp),
        cpu0 = sym CPU0,
        thread0 = sym THREAD0,
        check_paging_mode = sym check_paging_mode,
        relocate = sym relocate,
        startup = sym startup,
    );
}

/// Check if a paging mode is supported on the CPU, by turning it on for a moment.
///
/// `mode` is the mode's value for `satp.MODE`, and `shift` log2 of the size of a leaf in its
/// root table. The probe maps the root leaf holding this function to itself in
/// `boot_ptable_l1`, writes `satp`, and reads it back in the same instruction that turns
/// paging off again. A mode the hart doesn't support leaves `satp` unchanged; one it does
/// lets execution continue, through the identity mapping.
///
/// Returns 0 if it is, 1 if it isn't, or a [`BootError`] if the check
/// couldn't be made ([`ProbeFault`], [`ProbeSpansLeaf`]).
///
/// Uses only `t0`-`t6` and `a0`, and no stack. `boot_ptable_l1` must be empty when it's
/// called, and is again when it returns, on every path. The probe's translation may stay
/// cached, so the `satp` write that turns paging on for good needs an `sfence.vma` first.
///
/// This function runs *before* relocations are applied, so it must not require any of its own.
///
/// [`ProbeFault`]: BootError::ProbeFault
/// [`ProbeSpansLeaf`]: BootError::ProbeSpansLeaf
#[unsafe(naked)]
unsafe extern "C" fn check_paging_mode(mode: Mode, shift: u32) -> isize {
    naked_asm!(
        "
        1:
            lla         t0, 2f
            csrrw       t6, stvec, t0
        ",
        "
            lla         t0, 1b
            lla         t1, 4f
            xor         t1, t0, t1
            srl         t1, t1, a1
            bnez        t1, 3f
        ",
        "
            srl         t1, t0, a1
            andi        t2, t1, 511
            slli        t2, t2, 3
            lla         t3, boot_ptable_l1
            add         t2, t3, t2
            sll         t1, t1, a1
            srli        t1, t1, {page_shift} - {pte_ppn_shift}
            ori         t1, t1, {pte_probe_flags}
            sd          t1, (t2)
            sfence.vma  zero, zero
        ",
        "
            srli        t3, t3, {page_shift}
            slli        t4, a0, {satp_mode_shift}
            or          t3, t3, t4
            csrw        satp, t3
            csrrw       t4, satp, zero
            sd          zero, (t2)
            csrw        stvec, t6
            xor         a0, t3, t4
            snez        a0, a0
            ret
        ",
        "
        .p2align 2
        2:  csrw        satp, zero
            sd          zero, (t2)
            li          a0, {err_probe_fault}
            j           5f
        3:  li          a0, {err_probe_spans_leaf}
        5:  csrw        stvec, t6
            ret
        4:
        ",
        err_probe_fault = const BootError::ProbeFault as isize,
        err_probe_spans_leaf = const BootError::ProbeSpansLeaf as isize,
        page_shift = const PAGE_SHIFT,
        pte_ppn_shift = const PTE_PPN_SHIFT,
        satp_mode_shift = const Satp::MODE_SHIFT,
        pte_probe_flags = const Pte::V.union(Pte::R).union(Pte::X).union(Pte::A).bits(),
    );
}

/// Applies the kernel's own relocations: for each `R_RISCV_RELATIVE` in the
/// `DT_RELA` table that `dyntab` (`_DYNAMIC`) names, stores `base` plus its
/// addend at `base` plus its offset. `base` is where the image is mapped,
/// [`KERNEL_START`].
///
/// Returns 0, or a [`BootError`] for a table or relocation it can't apply.
///
/// It runs before its own relocations are applied, so it must not need any:
/// nothing that reads a pointer from static data. That rules out panics
/// (their locations hold pointers), `fmt`, trait objects, and slice indexing
/// that could panic; raw pointer reads and writes are fine.
unsafe extern "C" fn relocate(base: usize, dyntab: *const elf::Dyn) -> isize {
    let relocation_table = {
        let mut table_addr = 0;
        let mut table_size = 0;
        let mut i = 0;

        loop {
            let entry = unsafe { *dyntab.add(i) };

            match entry.tag {
                DynTag::NULL => break,
                DynTag::RELA => table_addr = entry.value,
                DynTag::RELASZ => table_size = entry.value,
                _ => (),
            }

            i += 1;
        }

        if table_addr == 0 {
            return 0;
        }
        if table_size == 0 {
            return BootError::RelaNoSize as isize;
        }

        let data = base.wrapping_add(table_addr) as *const Rela;
        let len = table_size / size_of::<Rela>();

        unsafe { core::slice::from_raw_parts(data, len) }
    };

    for reloc in relocation_table {
        match reloc.kind() {
            RelocKind::RISCV_NONE => {}
            RelocKind::RISCV_IRELATIVE => {}
            RelocKind::RISCV_RELATIVE => {
                let target = base.wrapping_add(reloc.offset as usize) as *mut usize;
                let value = base.wrapping_add(reloc.addend as usize);
                unsafe { *target = value };
            }
            _ => return BootError::UnknownReloc as isize,
        }
    }

    for reloc in relocation_table {
        match reloc.kind() {
            RelocKind::RISCV_NONE => {}
            RelocKind::RISCV_RELATIVE => {}
            RelocKind::RISCV_IRELATIVE => {
                // TODO
                return BootError::IrelativeUnsupported as isize;
            }
            _ => return BootError::UnknownReloc as isize,
        }
    }

    0
}

/// Called by `_start` once Rust code can run: paging is on, the kernel runs at
/// its higher-half address, and its relocations are applied. `bootinfo` is
/// [`BOOTINFO`], through its virtual address.
extern "C" fn startup(bootinfo: &BootInfo) -> ! {
    // `_start` runs only on the boot hart, which is `CPU0`.
    let cpu = cpu::current();
    assert!(core::ptr::eq(cpu, &CPU0));
    cpu.md.hartid.set(bootinfo.hartid);

    sbi::init();
    println!(
        "bolt: hart {}, device tree at {:#x}",
        cpu.md.hartid.get(),
        bootinfo.dtb_paddr
    );
    mmu::bootstrap();

    find_physical_memory(bootinfo);

    crate::kern::main()
}

/// Uses the device tree to detect all usable physical memory in the system.
fn find_physical_memory(bootinfo: &BootInfo) {
    // The device tree is accessed through the direct map.
    let dtb = mmu::phys_to_ptr::<u8>(PhysAddr::new(bootinfo.dtb_paddr));

    // SAFETY: `Fdt` will still validate the data, but we have to trust the firmware that
    // the address points to readable memory.
    let fdt = match unsafe { Fdt::from_ptr(dtb) } {
        Ok(fdt) => fdt,
        Err(err) => {
            panic!("invalid device tree ({dtb:p}): {err}");
        }
    };

    // In the root of the tree, find all nodes with a `device_type` of `memory`.
    // The `reg` property of such nodes describes ranges of physical memory in the system.
    for node in fdt
        .root()
        .children()
        .filter(|node| node.device_type() == Some("memory"))
    {
        for reg in node.reg().into_iter().flatten() {
            let reg = match reg {
                Ok(reg) => reg,
                Err(err) => {
                    println!("malformed `reg` property in `{}`: {err}", node.path());
                    continue;
                }
            };

            let addr = PhysAddr::new(reg.addr as usize);
            let size = reg.size as usize;
            if let Err(err) = vm::phys::add_region(addr, size) {
                println!(
                    "bolt: skipping memory region {:?}: {err:?}",
                    addr..addr + size
                );
            }
        }
    }

    fn reserve(start: usize, size: usize) {
        let start = PhysAddr::new(start);
        let end = start + size;
        if let Err(err) = vm::phys::reserve_region(start, size) {
            panic!("failed to reserve memory region {:?}: {err:?}", start..end);
        }
    }

    // If there is a `/reserved-memory` node, the `reg` property of each child describes
    // ranges of memory which must not be used by the kernel.
    for node in fdt
        .find_node("/reserved-memory")
        .into_iter()
        .flat_map(|node| node.children())
    {
        for reg in node.reg().into_iter().flatten() {
            let reg = match reg {
                Ok(reg) => reg,
                Err(err) => {
                    panic!(
                        "malformed `reg` property in reserved `{}`: {err}",
                        node.path()
                    );
                }
            };

            reserve(reg.addr as usize, reg.size as usize);
        }
    }

    // Exclude any entries in the device tree's memory reservation block.
    for entry in fdt.memory_reservations {
        reserve(entry.addr.get() as usize, entry.size.get() as usize);
    }

    // Exclude the device tree. It could be reclaimed later.
    reserve(bootinfo.dtb_paddr, fdt.total_size());

    // Exclude the kernel itself.
    let kernel_image = mmu::kernel_image();
    reserve(
        kernel_image.start.as_usize(),
        kernel_image.end - kernel_image.start,
    );
}
