// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Per-CPU data.
//!
//! Each CPU has a [`Cpu`], which the architecture keeps a pointer to while
//! in the kernel (`gp` on RISC-V). The boot CPU's is [`CPU0`], a static,
//! since it's needed before there's an allocator; the others are allocated
//! when their CPUs are brought up.

use core::cell::Cell;

use crate::arch::{self, CpuData};
use crate::kern::ipl::Ipl;
use crate::kern::thread::{THREAD0, Thread};

/// One CPU's data.
///
/// `repr(C)` keeps the fields in the order written, so the ones the trap
/// entry reads stay first, within reach of a short offset from `gp`.
#[repr(C)]
pub struct Cpu {
    /// Where the trap entry parks the user's `sp` while it switches stacks.
    pub scratch: Cell<usize>,
    /// The top of the current thread's kernel stack, where traps from user
    /// mode start.
    pub kstackp: Cell<usize>,
    /// The thread running on this CPU.
    pub current_thread: Cell<*const Thread>,
    pub current_ipl: Cell<Ipl>,
    /// The architecture's part.
    pub md: CpuData,
}

// SAFETY: A `Cpu`'s fields are only accessed by the CPU it describes: by its
// trap entry, and by code running on it, which finds it through the
// architecture's per-CPU pointer. A field another CPU must reach will need
// an atomic or a lock instead of a `Cell`.
unsafe impl Sync for Cpu {}

/// The boot CPU's [`Cpu`].
pub static CPU0: Cpu = Cpu {
    scratch: Cell::new(0),
    kstackp: Cell::new(0),
    current_thread: Cell::new(&raw const THREAD0),
    current_ipl: Cell::new(Ipl::High),
    md: CpuData::new(),
};

/// The [`Cpu`] of the CPU this code is running on.
///
/// Unless preemption is disabled, the thread may move to another CPU at any
/// moment, after which this is no longer its CPU. The reference itself stays
/// valid: `Cpu`s are never freed.
#[inline(always)]
pub fn current() -> &'static Cpu {
    // SAFETY: The architecture's entry point sets the per-CPU pointer before
    // any Rust code that calls this, and it always points to a `Cpu`, which
    // is never freed.
    unsafe { &*arch::current_cpu() }
}
