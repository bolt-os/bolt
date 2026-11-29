// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! The panic handler.

use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use super::console::println;
use crate::arch::{self, Shutdown};

static PANICKING: AtomicBool = AtomicBool::new(false);

#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    if PANICKING.swap(true, Ordering::Relaxed) {
        // A panic while reporting one: printing again could recurse.
        arch::halt();
    }
    match info.location() {
        Some(loc) => println!("panic: {}\n    at {loc}", info.message()),
        None => println!("panic: {}", info.message()),
    }
    #[cfg(ktest)]
    super::ktest::panicked();
    arch::shutdown(Shutdown::Failure)
}
