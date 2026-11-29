// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Machine-dependent code.
//!
//! Each architecture has a directory named for its family (`riscv`, `x86`),
//! selected here by `target_arch` and re-exported as `crate::arch`. The rest
//! of the kernel uses only `crate::arch`, never a family's module directly.
//!
//! Every architecture provides:
//!
//! - an entry point, which sets up enough to run Rust code (a stack, the
//!   kernel's own relocations) and then calls [`kern::main`];
//! - `console_write(&[u8])`, which writes to the early console;
//! - `shutdown(Shutdown) -> !`, which powers the machine off;
//! - `halt() -> !`, which stops this CPU without powering off;
//! - `CpuData`, its part of each CPU's [`Cpu`], with a `const fn new()`;
//! - `current_cpu() -> *const Cpu`, the current CPU's `Cpu`, from a register
//!   its entry point sets before any Rust code that might ask;
//! - `current_ipl() -> Ipl` and `set_current_ipl(Ipl)`, the current CPU's
//!   `Cpu::current_ipl`, each one access relative to that register, so a
//!   thread that migrates still reaches the CPU it's on;
//! - an `ipl` module, with `raised` and `lowered`, which [`kern::ipl`] calls
//!   after it changes the level, to mask interrupts in hardware.
//!
//! Its build files, the linker script and `arch.mk`, are in
//! sys/conf/<family>/ (see sys/kernel/Makefile).
//!
//! [`kern::main`]: crate::kern::main
//! [`Cpu`]: crate::kern::cpu::Cpu
//! [`kern::ipl`]: crate::kern::ipl

#[cfg(target_arch = "riscv64")]
mod riscv;
#[cfg(target_arch = "riscv64")]
pub use riscv::*;

#[cfg(not(target_arch = "riscv64"))]
compile_error!("no kernel for this architecture");

/// How [`shutdown`] ends a run. Under QEMU, it decides the exit status, which
/// tells a test harness whether the run passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shutdown {
    Success,
    Failure,
}
