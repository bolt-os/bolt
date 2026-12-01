// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Physical and virtual addresses.
//!
//! Both are plain integers, without provenance: a virtual address is a place
//! in an address space, not something to dereference.

use core::fmt;
use core::ops::{Add, Sub};

use crate::vm::{PAGE_OFFSET_MASK, PAGE_SHIFT};

/// Defines an address type, a `usize` with alignment and arithmetic.
macro_rules! addr_wrapper {
    ($(#[$meta:meta])* $name:ident) => {

        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(usize);

        #[allow(dead_code)]
        impl $name {
            /// Nothing about `addr` is checked.
            pub const fn new(addr: usize) -> $name {
                Self(addr)
            }

            pub const fn as_usize(self) -> usize {
                self.0
            }

            /// Rounds down to a multiple of `align`, which must be a power of two.
            pub const fn align_down(self, align: usize) -> $name {
                debug_assert!(align.is_power_of_two());
                Self(self.0 & !(align - 1))
            }

            /// Rounds up to a multiple of `align`, which must be a power of two.
            /// Past the top of the address space, it overflows as `+` does.
            pub const fn align_up(self, align: usize) -> $name {
                debug_assert!(align.is_power_of_two());
                let mask = align - 1;
                Self((self.0 + mask) & !mask)
            }

            /// Whether this is a multiple of `align`, which must be a power of two.
            pub const fn is_aligned(self, align: usize) -> bool {
                debug_assert!(align.is_power_of_two());
                self.0 & (align - 1) == 0
            }

            /// The offset into the page this address is in.
            pub const fn page_offset(self) -> usize {
                self.0 & PAGE_OFFSET_MASK
            }

            /// Adds `rhs`, or gives `None` if that overflows.
            pub const fn checked_add(self, rhs: usize) -> Option<$name> {
                match self.0.checked_add(rhs) {
                    Some(addr) => Some(Self(addr)),
                    None => None,
                }
            }
        }

        /// The type and the address in hex: `PhysAddr(0x80200000)`.
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({:#x})"), self.0)
            }
        }

        /// Moves the address up by `rhs` bytes.
        impl Add<usize> for $name {
            type Output = Self;

            fn add(self, rhs: usize) -> Self::Output {
                Self(self.0 + rhs)
            }
        }

        /// The distance in bytes from `rhs` up to this address, which must not be below it.
        impl Sub for $name {
            type Output = usize;

            fn sub(self, rhs: Self) -> Self::Output {
                self.0 - rhs.0
            }
        }

        /// Moves the address down by `rhs` bytes.
        impl Sub<usize> for $name {
            type Output = Self;

            fn sub(self, rhs: usize) -> Self::Output {
                Self(self.0 - rhs)
            }
        }
    };
}

addr_wrapper! {
    /// An address in physical memory.
    PhysAddr
}

impl PhysAddr {
    /// Returns the number of the page containing this address: the address divided by the page
    /// size.
    pub fn page_number(self) -> usize {
        self.0 >> PAGE_SHIFT
    }
}

addr_wrapper! {
    /// An address in a virtual address space, the kernel's or a user's.
    VirtAddr
}
