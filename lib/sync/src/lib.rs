// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

#![doc = include_str!("../README.md")]
#![cfg_attr(not(test), no_std)]

mod env;
pub mod mutex;
mod shim;

pub use env::Env;
