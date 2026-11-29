// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! The kernel console, and the `print!` and `println!` macros that write to
//! it.
//!
//! Output goes to the architecture's early console. Nothing serializes it
//! yet: only one CPU runs.

use core::fmt::{self, Write};

use crate::arch;

struct Console;

impl Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        // A terminal needs a carriage return to go back to the first column.
        let mut lines = s.split('\n');
        if let Some(first) = lines.next() {
            arch::console_write(first.as_bytes());
        }
        for line in lines {
            arch::console_write(b"\r\n");
            arch::console_write(line.as_bytes());
        }
        Ok(())
    }
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments<'_>) {
    // The console can't fail.
    let _ = Console.write_fmt(args);
}

/// Prints to the kernel console.
#[allow(unused_macros)]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::kern::console::_print(format_args!($($arg)*))
    };
}

/// Prints to the kernel console, with a newline.
macro_rules! println {
    () => {
        $crate::kern::console::_print(format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::kern::console::_print(format_args!("{}\n", format_args!($($arg)*)))
    };
}

#[allow(unused_imports)]
pub(crate) use {print, println};
