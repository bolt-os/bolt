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
