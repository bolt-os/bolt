// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

#![doc = include_str!("../README.md")]
#![cfg_attr(not(test), no_std)]

mod fixed_vec;
pub mod range_set;

pub use fixed_vec::FixedVec;
pub use range_set::FixedRangeSet;
