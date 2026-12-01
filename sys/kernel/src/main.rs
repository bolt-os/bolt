// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! The bolt kernel.

#![no_std]
#![no_main]
// For bitfield!'s generated names.
#![feature(macro_metavar_expr_concat)]
#![feature(negative_impls)]

mod arch;
mod kern;
mod vm;

/// A result whose error, by default, is the kernel's [`Error`].
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// The kinds of error the kernel reports.
///
/// The set is flat: errors from other layers and crates are converted into one of these kinds,
/// never wrapped, and the context of a failure comes from where it's reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// Something with a limited capacity is full.
    NoSpace,
    /// There's not enough free memory.
    OutOfMemory,
}
