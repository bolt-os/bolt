// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Control and status registers.
//!
//! Each register is a [`bitfield!`](bitfield::bitfield) type with functions
//! to read and write it, defined by `csr!`. Layouts are from the RISC-V
//! Privileged Architecture, version 1.13.

/// Defines a CSR type: a [`bitfield!`](bitfield::bitfield) named for the
/// register, with `read`, `write`, `set` and `clear`.
///
/// Writes order memory accesses like a function call (no `nomem`), since
/// CSRs change what memory is accessible and when interrupts can run.
macro_rules! csr {
    (
        $(#[$attr:meta])*
        $vis:vis struct $name:ident($csr:ident) {
            $($body:tt)*
        }
    ) => {
        ::bitfield::bitfield! {
            $(#[$attr])*
            $vis struct $name: usize {
                $($body)*
            }
        }

        impl $name {
            #[doc = concat!("Reads `", stringify!($csr), "`.")]
            pub fn read() -> Self {
                let bits: usize;
                // SAFETY: Reading this CSR has no side effects.
                unsafe {
                    ::core::arch::asm!(
                        concat!("csrr {}, ", stringify!($csr)),
                        out(reg) bits,
                        options(nomem, nostack),
                    )
                };
                Self::from_bits(bits)
            }

            #[doc = concat!("Writes `", stringify!($csr), "`.")]
            ///
            /// # Safety
            ///
            /// The new value must be one this hart's code is prepared for.
            pub unsafe fn write(value: Self) {
                // SAFETY: The caller's obligation.
                unsafe {
                    ::core::arch::asm!(
                        concat!("csrw ", stringify!($csr), ", {}"),
                        in(reg) value.bits(),
                        options(nostack),
                    )
                };
            }

            #[doc = concat!("Sets `bits` in `", stringify!($csr),
                "`, leaving the rest, and returns the old value.")]
            ///
            /// # Safety
            ///
            /// As for [`write`](Self::write).
            pub unsafe fn set(bits: Self) -> Self {
                let old: usize;
                // SAFETY: The caller's obligation.
                unsafe {
                    ::core::arch::asm!(
                        concat!("csrrs {}, ", stringify!($csr), ", {}"),
                        out(reg) old,
                        in(reg) bits.bits(),
                        options(nostack),
                    )
                };
                Self::from_bits(old)
            }

            #[doc = concat!("Clears `bits` in `", stringify!($csr),
                "`, leaving the rest, and returns the old value.")]
            ///
            /// # Safety
            ///
            /// As for [`write`](Self::write).
            pub unsafe fn clear(bits: Self) -> Self {
                let old: usize;
                // SAFETY: The caller's obligation.
                unsafe {
                    ::core::arch::asm!(
                        concat!("csrrc {}, ", stringify!($csr), ", {}"),
                        out(reg) old,
                        in(reg) bits.bits(),
                        options(nostack),
                    )
                };
                Self::from_bits(old)
            }
        }
    };
}

mod satp;
mod scause;
mod sie;
mod sip;
mod sstatus;

pub use satp::{Mode, Satp};
pub use scause::{Cause, Exception, Interrupt, Scause};
pub use sie::Sie;
pub use sip::Sip;
pub use sstatus::{ExtStatus, Sstatus, Xlen};
