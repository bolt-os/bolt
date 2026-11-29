// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

csr! {
    /// The supervisor interrupt-pending register: which interrupts are
    /// waiting, laid out as `sie`. Most bits only reflect their source and
    /// clear when it's dealt with; S-mode can set and clear `SSIP` itself.
    pub struct Sip(sip) {
        /// A software interrupt (an inter-processor interrupt) is pending.
        SSIP: 1,
        /// A timer interrupt is pending.
        STIP: 5,
        /// An external interrupt is pending.
        SEIP: 9,
        /// A counter overflow interrupt is pending (Sscofpmf).
        LCOFIP: 13,
    }
}
