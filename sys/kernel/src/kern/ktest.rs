// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Kernel tests, in a kernel built for them (`make test`, `--cfg ktest`).
//!
//! Tests sit next to the code they test, declared with [`ktest!`]:
//!
//! ```rust,ignore
//! #[cfg(ktest)]
//! mod tests {
//!     use crate::kern::ktest::ktest;
//!
//!     ktest! {
//!         fn nesting() {
//!             // ...
//!         }
//!     }
//! }
//! ```
//!
//! A test fails by panicking. The kernel boots as usual, then [`run`] runs
//! every test in one boot and powers off, which ends QEMU with a status
//! saying whether they passed.
//!
//! The results are KTAP, as Linux's KUnit prints them: a plan line with the
//! number of tests, then `ok N name` or `not ok N name` for each, so the
//! runner can tell a run that stopped early from one that passed. Each test's
//! name is printed as a `#` line before it starts, so a test that hangs can
//! be named when the runner times it out.
//!
//! Panics abort, so a failing test ends the run, and a test can't expect a
//! panic. Running one test per boot, chosen by a boot argument, will allow
//! both.

use core::fmt;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::arch::{self, Shutdown};
use crate::kern::console::println;
use crate::kern::ipl::{self, Ipl};

/// A test, as [`ktest!`] declares it.
#[repr(C)]
pub struct Test {
    /// The module it's declared in, from `module_path!()`.
    pub module: &'static str,
    pub name: &'static str,
    pub func: fn(),
}

impl fmt::Display for Test {
    /// The test's name without the crate or a `tests` module:
    /// `kern::ipl::nesting`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.module.split_once("::").map_or("", |(_, rest)| rest);
        let path = path
            .strip_suffix("::tests")
            .or_else(|| (path == "tests").then_some(""))
            .unwrap_or(path);
        if path.is_empty() {
            f.write_str(self.name)
        } else {
            write!(f, "{path}::{}", self.name)
        }
    }
}

/// Declares tests: each `fn name() { ... }` is a test, run by [`run`].
macro_rules! ktest {
    ($($(#[$attr:meta])* fn $name:ident() $body:block)*) => {
        $(
            $(#[$attr])*
            fn $name() $body

            const _: () = {
                #[used]
                #[unsafe(link_section = ".ktest")]
                static TEST: $crate::kern::ktest::Test = $crate::kern::ktest::Test {
                    module: module_path!(),
                    name: stringify!($name),
                    func: $name,
                };
            };
        )*
    };
}
pub(crate) use ktest;

/// Every test, from the `.ktest` section the linker script gathers them in.
fn tests() -> &'static [Test] {
    // Only their addresses are used: `u8`, since a `Test` isn't FFI-safe.
    unsafe extern "C" {
        static __ktest_start: u8;
        static __ktest_end: u8;
    }
    let start = (&raw const __ktest_start).cast::<Test>();
    let end = (&raw const __ktest_end).cast::<Test>();
    // SAFETY: The linker script puts only `Test`s between the two symbols,
    // each a static that `ktest!` declared: valid, aligned, and contiguous,
    // since a `Test`'s size is a multiple of its alignment. They're never
    // written.
    unsafe {
        let len = end.offset_from_unsigned(start);
        core::slice::from_raw_parts(start, len)
    }
}

/// The number of the test running, from 1, or 0 between tests: for
/// [`panicked`].
static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Runs every test, then powers off: with [`Shutdown::Success`] if they all
/// passed. A test that fails panics, and the panic handler reports it
/// through [`panicked`].
pub fn run() -> ! {
    let tests = tests();
    println!("KTAP version 1");
    println!("1..{}", tests.len());

    // Tests run where ordinary kernel code does: at the lowest level. Nothing
    // has lowered it since boot.
    // SAFETY: Nothing relies on the boot level being raised: no guard is
    // alive, and interrupts aren't enabled.
    unsafe { ipl::set(Ipl::Low) };

    for (i, test) in tests.iter().enumerate() {
        let n = i + 1;
        println!("# {test}");
        CURRENT.store(n, Ordering::Relaxed);
        (test.func)();

        // A test must leave the CPU as it found it, or the next test would
        // run in its leftovers.
        assert_eq!(ipl::current(), Ipl::Low, "test left the IPL raised");
        assert!(
            arch::ipl::nothing_masked(),
            "test left interrupts masked for the IPL"
        );
        CURRENT.store(0, Ordering::Relaxed);
        println!("ok {n} {test}");
    }

    println!("# {} passed", tests.len());
    arch::shutdown(Shutdown::Success)
}

/// Called by the panic handler, after printing the panic: reports the
/// running test, if there is one, as failed.
pub fn panicked() {
    let n = CURRENT.load(Ordering::Relaxed);
    if n != 0 {
        println!("not ok {n} {}", tests()[n - 1]);
    }
}
