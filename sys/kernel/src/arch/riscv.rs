// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! 64-bit RISC-V, started in S-mode by SBI firmware.

mod cpu;
mod csr;
mod entry;
pub mod ipl;
pub mod mmu;
mod sbi;
mod trap;

pub use cpu::{CpuData, current_cpu, current_ipl, set_current_ipl};
pub use sbi::{console_write, shutdown};

/// Stops this hart without powering off.
pub fn halt() -> ! {
    loop {
        // SAFETY: `wfi` only waits. Interrupts are disabled, so it may return
        // spuriously but never runs a handler; the loop waits again.
        unsafe { core::arch::asm!("wfi", options(nomem, nostack)) };
    }
}
