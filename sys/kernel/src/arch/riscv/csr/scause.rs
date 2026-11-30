// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

use core::fmt;

csr! {
    /// The supervisor trap cause register: what the last trap into S-mode
    /// was. [`Scause::cause`] decodes it.
    pub struct Scause(scause) {
        /// The cause's code: an [`Exception`], or an [`Interrupt`] if
        /// `INTERRUPT` is set.
        code: 0..63,
        /// The trap was an interrupt (set) or an exception (clear).
        INTERRUPT: 63,
    }
}

/// Defines the named codes of a cause type, and `name()` to look them up.
macro_rules! codes {
    ($ty:ident { $($(#[$m:meta])* $name:ident = $code:literal, $text:literal;)* }) => {
        impl $ty {
            $(
                $(#[$m])*
                #[allow(dead_code)]
                pub const $name: Self = Self($code);
            )*

            /// The code's name, if it's one this kernel knows.
            pub const fn name(self) -> Option<&'static str> {
                match self.0 {
                    $($code => Some($text),)*
                    _ => None,
                }
            }
        }
    };
}

/// A synchronous trap's cause, in `scause`'s `code`.
///
/// Not an enum: every code is valid. Some are reserved for custom use, and
/// newer extensions add more, so a code without a name here is unknown to
/// this kernel, not impossible.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Exception(pub usize);

codes!(Exception {
    INSTRUCTION_MISALIGNED = 0, "instruction address misaligned";
    INSTRUCTION_ACCESS_FAULT = 1, "instruction access fault";
    ILLEGAL_INSTRUCTION = 2, "illegal instruction";
    BREAKPOINT = 3, "breakpoint";
    LOAD_MISALIGNED = 4, "load address misaligned";
    LOAD_ACCESS_FAULT = 5, "load access fault";
    STORE_MISALIGNED = 6, "store address misaligned";
    STORE_ACCESS_FAULT = 7, "store access fault";
    /// An `ecall` from U-mode.
    USER_ECALL = 8, "ecall from U-mode";
    /// An `ecall` from S-mode.
    SUPERVISOR_ECALL = 9, "ecall from S-mode";
    INSTRUCTION_PAGE_FAULT = 12, "instruction page fault";
    LOAD_PAGE_FAULT = 13, "load page fault";
    STORE_PAGE_FAULT = 15, "store page fault";
    /// A trap taken while `sstatus.SDT` was set (Ssdbltrp).
    DOUBLE_TRAP = 16, "double trap";
    /// A control-flow integrity check failed (Zicfilp, Zicfiss).
    SOFTWARE_CHECK = 18, "software check";
    HARDWARE_ERROR = 19, "hardware error";
});

impl fmt::Display for Exception {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(name) => f.write_str(name),
            None => write!(f, "exception {}", self.0),
        }
    }
}

/// An interrupt's cause, in `scause`'s `code`.
///
/// Not an enum: every code is valid. Codes from 16 up are local interrupts,
/// wired to the hart by the platform, and a driver for the hart's local
/// interrupt controller defines what they mean.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interrupt(pub usize);

codes!(Interrupt {
    /// An inter-processor interrupt.
    SOFTWARE = 1, "software interrupt";
    TIMER = 5, "timer interrupt";
    /// From the platform's interrupt controller (the PLIC).
    EXTERNAL = 9, "external interrupt";
    /// A performance counter overflowed (Sscofpmf).
    COUNTER_OVERFLOW = 13, "counter overflow interrupt";
});

impl fmt::Display for Interrupt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(name) => f.write_str(name),
            None if self.0 >= 16 => write!(f, "local interrupt {}", self.0),
            None => write!(f, "interrupt {}", self.0),
        }
    }
}

/// A trap's cause, decoded from [`Scause`]. Exceptions and interrupts have
/// separate codes: exception 9 is an `ecall` from S-mode, interrupt 9 an
/// external interrupt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cause {
    Exception(Exception),
    Interrupt(Interrupt),
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cause::Exception(e) => e.fmt(f),
            Cause::Interrupt(i) => i.fmt(f),
        }
    }
}

impl Scause {
    /// The trap's cause.
    pub fn cause(self) -> Cause {
        if self.contains(Self::INTERRUPT) {
            Cause::Interrupt(Interrupt(self.code()))
        } else {
            Cause::Exception(Exception(self.code()))
        }
    }
}
