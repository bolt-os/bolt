// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Where a lock runs.

/// What a lock needs from the place it runs.
///
/// Locks are generic over it, so the same algorithm runs in the kernel, where
/// taking a spin lock raises the interrupt priority level, and in host tests
/// under Miri and loom, where nothing needs raising. The kernel implements it
/// once and names its locks with type aliases, so it never spells the
/// parameter out.
///
/// What an adaptive mutex needs on top (whether the owner is running, and
/// blocking on and waking a lock) will be added with it.
///
/// # Safety
///
/// [`enter`](Env::enter) must keep this CPU from running anything else that
/// takes a lock entered at the same level, until `Held` drops: in the
/// kernel, by raising the IPL to the level. A spin lock relies on it never to
/// spin against its own holder on one CPU, which would never finish.
pub unsafe trait Env {
    /// The levels a spin lock can be taken at: in the kernel, `Ipl`.
    type Level: Copy;
    /// Kept while a spin lock is held: in the kernel, the IPL guard.
    type Held;

    /// Called before a spin lock is taken, at the lock's level.
    fn enter(level: Self::Level) -> Self::Held;
}

/// The environment for host tests.
#[cfg(test)]
pub(crate) struct TestEnv;

// SAFETY: On the host nothing interrupts a thread to run other code on it, so
// no thread can take a lock its own holder holds.
#[cfg(test)]
unsafe impl Env for TestEnv {
    type Level = ();
    type Held = ();

    fn enter(_level: ()) {}
}
