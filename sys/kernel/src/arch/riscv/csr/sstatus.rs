// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

use bitfield::bitenum;

csr! {
    /// The supervisor status register.
    ///
    /// Writing it can enable interrupts (`SIE`), expose user memory to every
    /// access (`SUM`), and decide what the next `sret` does (`SPP`, `SPIE`).
    pub struct Sstatus(sstatus) {
        /// Supervisor interrupts are enabled.
        SIE: 1,
        /// `SIE` before the last trap into S-mode; `sret` restores it.
        SPIE: 5,
        /// U-mode accesses memory big-endian.
        UBE: 6,
        /// The last trap into S-mode came from S-mode (set) or U-mode
        /// (clear). `sret` returns to it.
        SPP: 8,
        /// The vector extension's state.
        vs: 9..11 as ExtStatus,
        /// The floating-point extension's state.
        fs: 13..15 as ExtStatus,
        /// The summed state of the other user-mode extensions (read-only).
        xs: 15..17 as ExtStatus,
        /// S-mode may access user pages (Supervisor User Memory access).
        SUM: 18,
        /// Loads from pages that are executable but not readable succeed
        /// (Make eXecutable Readable).
        MXR: 19,
        /// A landing pad is expected at the target of the trapped indirect
        /// jump (Zicfilp).
        SPELP: 23,
        /// A trap into S-mode is a double trap (Ssdbltrp).
        SDT: 24,
        /// U-mode's XLEN (usually read-only).
        uxl: 32..34 as Option<Xlen>,
        /// `fs`, `vs` or `xs` is Dirty (read-only).
        SD: 63,
    }
}

bitenum! {
    /// The state of an extension's registers, in `sstatus`'s `fs`, `vs` and
    /// `xs`. The kernel uses it to save a thread's floating-point and vector
    /// registers only when they've changed.
    pub enum ExtStatus: u8 {
        /// The extension is off: using its instructions traps.
        Off = 0,
        /// The registers hold their initial values.
        Initial = 1,
        /// The registers match what was last saved.
        Clean = 2,
        /// The registers may have changed since they were last saved.
        Dirty = 3,
    }
}

bitenum! {
    /// A mode's XLEN, in `sstatus`'s `uxl`.
    pub enum Xlen: u8 {
        Rv32 = 1,
        Rv64 = 2,
        Rv128 = 3,
    }
}
