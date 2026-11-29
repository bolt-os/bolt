// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! RISC-V's per-CPU data, and finding the current CPU.

use core::arch::asm;
use core::cell::Cell;

use crate::kern::cpu::Cpu;

/// The RISC-V part of a [`Cpu`], its `md` field.
pub struct CpuData {
    /// The hart's ID, as the firmware and the device tree number it.
    pub hartid: Cell<usize>,
}

impl CpuData {
    /// A `CpuData` for a CPU not yet set up. `const`, for `CPU0`.
    pub const fn new() -> Self {
        Self {
            hartid: Cell::new(0),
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
