// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Where a lock runs.

/// What a lock needs from the place it runs.
///
/// A lock like [`SpinLock`](crate::mutex::spin::SpinLock) is generic over it,
/// so the same algorithm runs in the kernel, where taking a spin lock raises
/// the interrupt priority level, and in host tests under Miri and loom, where
/// nothing needs raising. The kernel implements it once and names its locks
/// with type aliases, so it never spells the parameter out.
///
/// A lock enters its level with [`enter`](Env::enter), and leaves it by
/// giving the [`Held`](Env::Held) that returns to [`exit`](Env::exit). It
/// exits only once it's released, since leaving the level while the lock is
/// held would let in something that takes the lock, like an interrupt
/// handler, to spin against its own CPU.
///
/// What an adaptive mutex needs on top (whether the owner is running, and
/// blocking on and waking a lock) will be added with it.
///
/// # Safety
///
/// [`enter`](Env::enter) must keep this CPU from running anything else that
/// takes a lock entered at the same level, until [`exit`](Env::exit) is
/// given the `Held` it returned: in the kernel, by raising the IPL to the
/// level. A spin lock relies on it never to spin against its own holder on
/// one CPU, which would never finish.
pub unsafe trait Env {
    /// The levels a spin lock can be taken at: in the kernel, `Ipl`.
    type Level: Copy;
    /// Kept while a spin lock is held, and given to [`exit`](Env::exit) to
    /// leave the level: in the kernel, the IPL guard, which restores the IPL
    /// from before when it drops.
    ///
    /// It needn't be a guard. It can be plain data that `exit` acts on, or
    /// something that mustn't be dropped at all, which `exit` takes apart.
    type Held;

    /// Enters `level`, before a spin lock is taken there, until `exit` is
    /// given what this returns.
    fn enter(level: Self::Level) -> Self::Held;

    /// Leaves the level [`enter`](Env::enter) entered, once the lock is
    /// released. By default, by dropping `held`, for a `Held` that's a guard.
    #[inline(always)]
    fn exit(held: Self::Held) {
        drop(held);
    }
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
