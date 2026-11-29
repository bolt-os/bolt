// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Calls into the SBI firmware (the RISC-V Supervisor Binary Interface).
//!
//! The console uses the Debug Console extension, or the legacy console call
//! if the firmware lacks it, and shutdown the System Reset extension.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::arch::Shutdown;

const EXT_LEGACY_PUTCHAR: usize = 0x01;
const EXT_LEGACY_SHUTDOWN: usize = 0x08;
const EXT_BASE: usize = 0x10;
const EXT_DBCN: usize = 0x4442_434e;
const EXT_SRST: usize = 0x5352_5354;

const BASE_PROBE_EXTENSION: usize = 3;
const DBCN_WRITE_BYTE: usize = 2;
const SRST_SYSTEM_RESET: usize = 0;
const SRST_SHUTDOWN: usize = 0;
const SRST_REASON_NONE: usize = 0;
const SRST_REASON_FAILURE: usize = 1;

/// Whether the firmware has the Debug Console extension. Until [`init`]
/// runs, the console uses the legacy call.
static HAS_DBCN: AtomicBool = AtomicBool::new(false);

/// Makes an SBI call and returns its value, or the SBI error code.
///
/// # Safety
///
/// The call must not break the kernel's invariants. Some calls take physical
/// addresses that the firmware reads or writes, or change the hart's state.
unsafe fn ecall(ext: usize, fid: usize, arg0: usize, arg1: usize) -> Result<usize, isize> {
    let error: isize;
    let value: usize;
    // SAFETY: the caller vouches for the call. The firmware preserves every
    // register but a0 and a1.
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") arg0 => error,
            inlateout("a1") arg1 => value,
            in("a6") fid,
            in("a7") ext,
            options(nostack),
        );
    }
    if error == 0 { Ok(value) } else { Err(error) }
}

fn probe(ext: usize) -> bool {
    // SAFETY: probing an extension has no effect.
    matches!(unsafe { ecall(EXT_BASE, BASE_PROBE_EXTENSION, ext, 0) }, Ok(v) if v != 0)
}

/// Finds out which extensions the firmware has.
pub fn init() {
    HAS_DBCN.store(probe(EXT_DBCN), Ordering::Relaxed);
}

/// Writes to the firmware's console.
pub fn console_write(bytes: &[u8]) {
    let dbcn = HAS_DBCN.load(Ordering::Relaxed);
    for &b in bytes {
        // SAFETY: writing a byte to the console touches no memory. A legacy
        // call that's missing fails harmlessly.
        let _ = unsafe {
            if dbcn {
                ecall(EXT_DBCN, DBCN_WRITE_BYTE, b.into(), 0)
            } else {
                ecall(EXT_LEGACY_PUTCHAR, 0, b.into(), 0)
            }
        };
    }
}

/// Powers the machine off through the firmware, or halts if it can't.
pub fn shutdown(how: Shutdown) -> ! {
    let reason = match how {
        Shutdown::Success => SRST_REASON_NONE,
        Shutdown::Failure => SRST_REASON_FAILURE,
    };
    // SAFETY: a reset request returns only if it failed, and then has had no
    // effect.
    unsafe {
        let _ = ecall(EXT_SRST, SRST_SYSTEM_RESET, SRST_SHUTDOWN, reason);
        let _ = ecall(EXT_LEGACY_SHUTDOWN, 0, 0, 0);
    }
    super::halt()
}
