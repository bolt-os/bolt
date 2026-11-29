// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Masking interrupts for the IPL, which [`kern::ipl`] keeps.
//!
//! RISC-V masks lazily. Raising the IPL only stores the new level: the
//! interrupts it holds off stay enabled in `sie`. If one arrives anyway, the
//! trap path calls [`defer`], which clears its `sie` bit, records it in
//! `CpuData::ipl_masked`, and returns; the interrupt stays pending in
//! `sip`. Lowering the IPL sets the recorded bits again for what the new
//! level allows, and a pending interrupt fires then. So the hardware is only
//! touched when an interrupt arrives while masked.
//!
//! [`kern::ipl`]: crate::kern::ipl

use core::arch::asm;
use core::mem::offset_of;

use super::csr::{Interrupt, Sie, Sstatus};
use crate::kern::cpu::{self, Cpu};
use crate::kern::ipl::{self, Ipl};

/// The level an interrupt belongs to: it's held off at that level and
/// above.
pub(super) fn level(intr: Interrupt) -> Ipl {
    match intr {
        Interrupt::SOFTWARE => Ipl::High,
        Interrupt::TIMER => Ipl::Sched,
        // External interrupts, and the local ones the platform defines,
        // including counter overflow, until something needs it higher.
        _ => Ipl::Device,
    }
}

/// Called by [`kern::ipl`](crate::kern::ipl) right after it raises the IPL
/// from `prev` to `new`. Lazy masking needs nothing here.
///
/// # Safety
///
/// Only `kern::ipl` calls this, after changing the level from `prev` to
/// `new`.
#[inline(always)]
pub unsafe fn raised(_prev: Ipl, _new: Ipl) {}

/// Called by [`kern::ipl`](crate::kern::ipl) right after it lowers the IPL
/// from `prev` to `new`: turns back on the interrupts masked lazily that
/// `new` allows.
///
/// # Safety
///
/// Only `kern::ipl` calls this, after changing the level from `prev` to
/// `new`. Setting `sie` bits enables interrupts.
#[inline(always)]
pub unsafe fn lowered(_prev: Ipl, new: Ipl) {
    if ipl_masked() != 0 {
        // SAFETY: The caller's obligation.
        unsafe { unmask(new) };
    }
}

/// Called by the trap path for an interrupt. If the IPL holds it off, masks
/// it in `sie` until the IPL drops below its level, and returns `true`: the
/// trap path then just returns, leaving the interrupt pending in `sip`.
///
/// # Safety
///
/// Only the trap path calls this, with interrupts disabled, for an
/// interrupt that arrived on this CPU.
pub(super) unsafe fn defer(intr: Interrupt) -> bool {
    if level(intr) <= ipl::current() {
        let bit = sie_bit(intr);
        // SAFETY: Clearing the bit only stops this interrupt trapping;
        // `unmask` sets it again.
        unsafe { Sie::clear(Sie::from_bits(bit)) };
        // Interrupts are disabled, so the thread can't migrate.
        let md = &cpu::current().md;
        md.ipl_masked.set(md.ipl_masked.get() | bit);
        true
    } else {
        false
    }
}

/// The slow path of [`lowered`]: sets the bits in `ipl_masked` whose
/// interrupts `new` allows, and forgets them.
///
/// # Safety
///
/// As for [`lowered`].
#[cold]
#[inline(never)]
unsafe fn unmask(new: Ipl) {
    // The trap path adds to `ipl_masked` as interrupts arrive. With
    // interrupts disabled it can't, and the thread can't migrate.
    // SAFETY: Clearing `SIE` only holds interrupts off; it's restored below.
    let sstatus = unsafe { Sstatus::clear(Sstatus::SIE) };

    let md = &cpu::current().md;
    let masked = md.ipl_masked.get();
    let mut allowed = 0;
    let mut rest = masked;
    while rest != 0 {
        let code = rest.trailing_zeros() as usize;
        rest &= rest - 1;
        if level(Interrupt(code)) > new {
            allowed |= 1 << code;
        }
    }
    md.ipl_masked.set(masked & !allowed);
    // SAFETY: These interrupts were enabled before `defer` masked them, and
    // the IPL no longer holds them off.
    unsafe { Sie::set(Sie::from_bits(allowed)) };

    if sstatus.contains(Sstatus::SIE) {
        // SAFETY: Restores `SIE` as it was.
        unsafe { Sstatus::set(Sstatus::SIE) };
    }
}

/// No interrupt is masked for the IPL, as at `Ipl::Low`: for the test
/// harness, which checks every test leaves the CPU as it found it.
#[cfg(ktest)]
pub fn nothing_masked() -> bool {
    ipl_masked() == 0
}

/// The interrupt's bit in `sie`.
fn sie_bit(intr: Interrupt) -> usize {
    // `sie` has a bit for every interrupt code the hart can take.
    assert!(intr.0 < usize::BITS as usize, "no sie bit for {intr}");
    1 << intr.0
}

/// This CPU's `ipl_masked`, loaded relative to `gp` in one instruction, so
/// a thread that migrates still reads the CPU it's on (see
/// `cpu::current_ipl`).
#[inline(always)]
fn ipl_masked() -> usize {
    let bits: usize;
    // SAFETY: `gp` points to a `Cpu`, and this loads its `md.ipl_masked`,
    // a `Cell<usize>`.
    unsafe {
        asm!(
            "ld {}, {off}(gp)",
            out(reg) bits,
            off = const offset_of!(Cpu, md.ipl_masked),
            options(readonly, nostack, preserves_flags),
        )
    };
    bits
}

#[cfg(ktest)]
mod tests {
    use super::*;
    use crate::arch::riscv::csr::Sip;
    use crate::kern::ipl::raise;
    use crate::kern::ktest::ktest;

    /// Runs `f` with software interrupts enabled, then disables them again.
    fn with_soft_interrupts(f: impl FnOnce()) {
        // SAFETY: Only software interrupts are enabled, and the trap path
        // handles them.
        unsafe {
            Sie::set(Sie::SSIE);
            Sstatus::set(Sstatus::SIE);
        }
        f();
        // SAFETY: Puts interrupts back as the test found them.
        unsafe {
            Sstatus::clear(Sstatus::SIE);
            Sie::clear(Sie::SSIE);
            Sip::clear(Sip::SSIP);
        }
    }

    /// Makes a software interrupt pending on this CPU.
    fn send_self() {
        // SAFETY: S-mode may set `SSIP`; the trap path handles the interrupt.
        unsafe { Sip::set(Sip::SSIP) };
    }

    fn taken() -> u64 {
        cpu::current().md.soft_interrupts.get()
    }

    ktest! {
        fn taken_when_not_held_off() {
            with_soft_interrupts(|| {
                let before = taken();
                let _sched = raise(Ipl::Sched);
                send_self();
                assert_eq!(taken(), before + 1, "held off at Sched");
            });
        }

        fn deferred_until_lowered() {
            with_soft_interrupts(|| {
                let before = taken();
                let high = raise(Ipl::High);
                send_self();
                assert_eq!(taken(), before, "taken at High");
                assert!(!Sie::read().contains(Sie::SSIE), "not masked in sie");
                assert!(Sip::read().contains(Sip::SSIP), "no longer pending");
                assert_eq!(ipl_masked(), Sie::SSIE.bits());

                drop(high);
                assert_eq!(taken(), before + 1, "not taken after lowering");
                assert_eq!(ipl_masked(), 0);
                assert!(Sie::read().contains(Sie::SSIE), "not unmasked in sie");
            });
        }

        fn delivered_at_a_level_that_allows_it() {
            with_soft_interrupts(|| {
                let before = taken();
                let sched = raise(Ipl::Sched);
                let high = raise(Ipl::High);
                send_self();
                assert_eq!(taken(), before, "taken at High");

                drop(high);
                assert_eq!(taken(), before + 1, "not taken at Sched");
                drop(sched);
            });
        }
    }
}
