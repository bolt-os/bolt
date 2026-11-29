// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! RISC-V's per-CPU data, and finding the current CPU.

use core::arch::asm;
use core::cell::Cell;
use core::mem::offset_of;

use crate::kern::cpu::Cpu;
use crate::kern::ipl::Ipl;

/// The RISC-V part of a [`Cpu`], its `md` field.
pub struct CpuData {
    /// The hart's ID, as the firmware and the device tree number it.
    pub hartid: Cell<usize>,
    /// The `sie` bits the trap path cleared because the IPL held their
    /// interrupts off (see `ipl`). Only this CPU's trap path and `ipl`, with
    /// interrupts disabled, change it.
    pub(super) ipl_masked: Cell<usize>,
    /// How many software interrupts this CPU has taken: a statistic. IPIs
    /// sent through SBI or an ACLINT arrive this way, but not those sent
    /// through an IMSIC, which arrive as external interrupts.
    pub(super) soft_interrupts: Cell<u64>,
}

impl CpuData {
    /// A `CpuData` for a CPU not yet set up. `const`, for `CPU0`.
    pub const fn new() -> Self {
        Self {
            hartid: Cell::new(0),
            ipl_masked: Cell::new(0),
            soft_interrupts: Cell::new(0),
        }
    }
}

/// The current CPU's [`Cpu`], from `gp`.
///
/// Valid from `_vmstart` on, which is before any Rust code but
/// `check_paging_mode` and `relocate` runs.
#[inline(always)]
pub fn current_cpu() -> *const Cpu {
    let cpu: *const Cpu;
    // SAFETY: Only reads `gp`. Not `pure`: `gp` changes when the thread
    // migrates, so two reads mustn't be merged across a preemption point.
    unsafe { asm!("mv {}, gp", out(reg) cpu, options(nomem, nostack, preserves_flags)) };
    cpu
}

/// The current CPU's IPL, loaded from its [`Cpu`] relative to `gp` in one
/// instruction.
///
/// Going through `gp` directly, rather than a pointer from [`current_cpu`],
/// keeps the access on whatever CPU the thread is on when it runs: a copied
/// pointer still names the old CPU after a migration.
#[inline(always)]
pub fn current_ipl() -> Ipl {
    let bits: u8;
    // SAFETY: `gp` points to a `Cpu` (see `current_cpu`), and the load reads
    // its `current_ipl`, a `Cell<Ipl>`, as the `u8` an `Ipl` is.
    unsafe {
        asm!(
            "lbu {}, {off}(gp)",
            out(reg) bits,
            off = const offset_of!(Cpu, current_ipl),
            options(readonly, nostack, preserves_flags),
        )
    };
    Ipl::from_bits(bits)
}

/// Stores the current CPU's IPL into its [`Cpu`] relative to `gp`, in one
/// instruction, for the same reason as [`current_ipl`].
///
/// The `asm!` block may access any memory, so the compiler doesn't move
/// memory accesses across it.
///
/// # Safety
///
/// Only `kern::ipl` changes the IPL, which keeps the hardware in step.
#[inline(always)]
pub unsafe fn set_current_ipl(ipl: Ipl) {
    // SAFETY: As for `current_ipl`, storing a valid `Ipl`. The caller keeps
    // the rest of the IPL's state consistent.
    unsafe {
        asm!(
            "sb {}, {off}(gp)",
            in(reg) ipl as u8,
            off = const offset_of!(Cpu, current_ipl),
            options(nostack, preserves_flags),
        )
    };
}
