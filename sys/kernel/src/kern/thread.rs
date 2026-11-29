// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Threads.
//!
//! The architecture keeps a pointer to the current thread while in the
//! kernel (`tp` on RISC-V). For now there's only [`THREAD0`], and a `Thread`
//! holds only what finding the current CPU needs.

use core::cell::Cell;

use crate::kern::cpu::{CPU0, Cpu};

/// A thread.
pub struct Thread {
    /// The CPU this thread is running on, or last ran on.
    pub cpu: Cell<*const Cpu>,
}

// SAFETY: A thread's fields are only accessed by the thread itself, or by
// the CPU it runs on. Fields the scheduler changes from other CPUs will need
// atomics or the thread's lock instead of `Cell`s.
unsafe impl Sync for Thread {}

/// The kernel's first thread, which `startup()` and [`kern::main`] run on,
/// on the boot stack.
///
/// [`kern::main`]: crate::kern::main
pub static THREAD0: Thread = Thread {
    cpu: Cell::new(&raw const CPU0),
};
