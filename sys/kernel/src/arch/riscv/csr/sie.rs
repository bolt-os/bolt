// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

csr! {
    /// The supervisor interrupt-enable register. An interrupt traps only if
    /// its bit is set here and in `sip`, and `sstatus.SIE` is set (or the
    /// hart is in U-mode). Bit `n` is interrupt code `n`; bits from 16 up
    /// are local interrupts, which the platform defines.
    pub struct Sie(sie) {
        /// Software interrupts: inter-processor interrupts.
        SSIE: 1,
        /// Timer interrupts.
        STIE: 5,
        /// External interrupts, from the PLIC.
        SEIE: 9,
        /// Counter overflow interrupts (Sscofpmf).
        LCOFIE: 13,
    }
}
