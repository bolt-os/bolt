// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Machine-independent kernel code.

pub mod console;
pub mod cpu;
pub mod ipl;
#[cfg(ktest)]
pub mod ktest;
mod panic;
pub mod sync;
pub mod thread;

use crate::{
    arch::{self, Shutdown},
    vm,
};
use console::println;

/// Runs the kernel, once the architecture's entry point has set up enough to
/// run Rust code.
pub fn main() -> ! {
    println!("bolt: hello");

    vm::bootstrap();

    // A kernel built for tests runs them, then powers off.
    #[cfg(ktest)]
    ktest::run();

    arch::shutdown(Shutdown::Success)
}
