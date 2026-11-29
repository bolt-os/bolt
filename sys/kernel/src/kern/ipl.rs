// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Interrupt priority levels.
//!
//! Each CPU has an IPL, which holds off the interrupts at or below it: code
//! that shares data with an interrupt handler raises the IPL to the
//! handler's level while it holds that data. [`raise`] returns a guard that
//! restores the old level when it drops, and guards drop in reverse order.
//!
//! This module keeps the level, in the CPU's [`Cpu`](super::cpu::Cpu). The
//! architecture's `ipl` module is told of every change, to mask interrupts
//! in hardware: eagerly, or lazily, once one arrives.
//!
//! A thread is only preempted at [`Ipl::Low`], and the scheduler resumes it
//! at `Low` on whichever CPU it lands on. So reading the level and then
//! storing a new one is safe even if the thread migrates in between: the
//! store goes to the CPU it's on now (see `arch::set_current_ipl`), whose
//! level is the `Low` it read.

use crate::arch;

/// An interrupt priority level. Each holds off the interrupts of the levels
/// below it, and its own.
///
/// The levels are the kernel's lock rules (which spin locks may be taken
/// where, and where a thread may sleep), so they're the same on every
/// architecture. Each architecture maps its interrupt sources onto them.
/// The values are consecutive, so an architecture can index a table by
/// level.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Ipl {
    /// Nothing is held off, and the thread may be preempted.
    Low = 0,
    /// Device interrupts: the interrupt layer itself (claiming from the
    /// controller, waking interrupt threads), and any handler that runs
    /// directly instead of in a thread.
    Device = 1,
    /// The timer, and with it the scheduler, whose spin locks are taken
    /// here.
    Sched = 2,
    /// Everything, including inter-processor interrupts.
    High = 3,
}

impl Ipl {
    /// The level with this value. Only the four levels are ever stored, so
    /// any other value means the per-CPU data is corrupt.
    pub const fn from_bits(bits: u8) -> Self {
        match bits {
            0 => Self::Low,
            1 => Self::Device,
            2 => Self::Sched,
            3 => Self::High,
            _ => panic!("corrupt IPL"),
        }
    }
}

/// Raises the current CPU's IPL to at least `ipl`, until the returned guard
/// drops. Raising to a level at or below the current one changes nothing.
#[inline(always)]
pub fn raise(ipl: Ipl) -> IplGuard {
    let previous_ipl = current();
    if ipl > previous_ipl {
        // SAFETY: Raising the level only holds off more interrupts, which
        // can't break what a lower level protects.
        unsafe { change(previous_ipl, ipl) };
    }
    IplGuard {
        previous_ipl,
        raised_to: ipl.max(previous_ipl),
    }
}

/// Restores the IPL from before [`raise`] when dropped.
///
/// It can't leave the CPU it raised the IPL on: it isn't `Send`.
#[must_use = "the IPL is restored when the guard drops"]
pub struct IplGuard {
    previous_ipl: Ipl,
    raised_to: Ipl,
}

impl !Send for IplGuard {}

impl Drop for IplGuard {
    fn drop(&mut self) {
        debug_assert_eq!(
            current(),
            self.raised_to,
            "IPL guards dropped out of order"
        );
        // SAFETY: This restores the level the guard raised from. Guards drop
        // in reverse order (checked above), so no guard still alive relies on
        // the level being higher.
        unsafe { set(self.previous_ipl) };
    }
}

/// Sets the current CPU's IPL to exactly `ipl`, up or down.
///
/// # Safety
///
/// Lowering the level must not break anything still relying on it: an
/// [`IplGuard`] that's still alive, or code up the stack that raised it. Only
/// the guard, the scheduler and the trap path call this.
#[inline(always)]
pub unsafe fn set(ipl: Ipl) {
    let previous_ipl = current();
    if ipl != previous_ipl {
        // SAFETY: The caller's obligation.
        unsafe { change(previous_ipl, ipl) };
    }
}

/// The current CPU's IPL.
///
/// Unless it's above [`Ipl::Low`], the thread may migrate at any moment,
/// but its level is `Low` on every CPU it might run on.
#[inline(always)]
pub fn current() -> Ipl {
    arch::current_ipl()
}

/// Changes the level from `previous_ipl`, which it must be, to `ipl`, and
/// tells the architecture.
///
/// The store comes first in both directions. When raising, the level must
/// be up before the protected code runs; the architecture masks lazily, as
/// interrupts arrive, by comparing against the stored level. When lowering,
/// the protected code has already run, and the architecture's `lowered`
/// unmasks what the new level allows: an interrupt that fires then must see
/// the new level. `set_current_ipl` keeps the compiler from moving memory
/// accesses across the store.
///
/// # Safety
///
/// As for [`set`].
#[inline(always)]
unsafe fn change(previous_ipl: Ipl, ipl: Ipl) {
    // SAFETY: Only this module changes the IPL, and it tells the
    // architecture right after.
    unsafe { arch::set_current_ipl(ipl) };
    if ipl > previous_ipl {
        // SAFETY: The level just changed from `previous_ipl` up to `ipl`.
        unsafe { arch::ipl::raised(previous_ipl, ipl) };
    } else {
        // SAFETY: The level just changed from `previous_ipl` down to `ipl`.
        unsafe { arch::ipl::lowered(previous_ipl, ipl) };
    }
}

#[cfg(ktest)]
mod tests {
    use super::*;
    use crate::kern::ktest::ktest;

    ktest! {
        fn raise_nests() {
            let device = raise(Ipl::Device);
            assert_eq!(current(), Ipl::Device);
            {
                let _high = raise(Ipl::High);
                assert_eq!(current(), Ipl::High);
            }
            assert_eq!(current(), Ipl::Device);
            drop(device);
            assert_eq!(current(), Ipl::Low);
        }

        fn raise_below_changes_nothing() {
            let _high = raise(Ipl::High);
            {
                let _sched = raise(Ipl::Sched);
                assert_eq!(current(), Ipl::High);
            }
            assert_eq!(current(), Ipl::High);
        }

        fn set_moves_both_ways() {
            // SAFETY: No guard is alive, and nothing else relies on the
            // level in a test.
            unsafe {
                set(Ipl::Sched);
                assert_eq!(current(), Ipl::Sched);
                set(Ipl::Device);
                assert_eq!(current(), Ipl::Device);
                set(Ipl::Low);
            }
            assert_eq!(current(), Ipl::Low);
        }
    }
}
