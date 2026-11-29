// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Machine-independent kernel code.

pub mod console;
pub mod cpu;
mod panic;
pub mod thread;
pub mod ipl;

use crate::arch::{self, Shutdown};
use console::println;

/// Runs the kernel, once the architecture's entry point has set up enough to
/// run Rust code.
pub fn main() -> ! {
    println!("bolt: hello");
    arch::shutdown(Shutdown::Success)
}
