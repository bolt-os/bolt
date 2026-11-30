// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Locks: the sync crate's, bound to the kernel's interrupt priority levels.
//!
//! A spin lock is for data an interrupt handler or the scheduler shares:
//! [`SpinMutex`] for a value, [`SpinLock`] where there's no one value to
//! protect. Taking one raises the IPL to the lock's [`SpinLevel`], which must
//! be the highest IPL of any code that takes it. A lock that a device
//! interrupt handler takes must be at [`SpinLevel::Device`] or above: at a
//! lower level, the handler could interrupt the lock's holder on its own CPU
//! and spin on the lock forever. Code already above a lock's level can take
//! it, since taking it never lowers the IPL.
//!
//! Data that only threads share isn't for a spin lock, since a thread that
//! holds one can't be preempted, but for an adaptive mutex, which doesn't
//! exist yet.

use ::sync::mutex;

use crate::kern::ipl::{self, Ipl, IplGuard};

/// A spin lock with no data of its own.
///
/// Taking it returns the [`IplGuard`], which must be given back to
/// [`unlock`](mutex::spin::SpinLock::unlock).
pub type SpinLock = mutex::spin::SpinLock<KernelEnv>;

/// A value behind a spin lock. [`new`](mutex::Mutex::new) is `const`, so it
/// can be a `static`.
pub type SpinMutex<T> = mutex::Mutex<T, SpinLock>;

/// A held [`SpinMutex`], through which its value is reached.
pub type SpinMutexGuard<'a, T> = mutex::MutexGuard<'a, T, SpinLock>;

/// The levels a spin lock can be taken at: the IPLs above [`Ipl::Low`].
///
/// A thread may be preempted at `Low`, so a spin lock taken there would let
/// another thread on the same CPU spin on it until the holder runs again.
/// Leaving `Low` out makes such a lock a compile error.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SpinLevel {
    /// [`Ipl::Device`].
    Device,
    /// [`Ipl::Sched`].
    Sched,
    /// [`Ipl::High`].
    High,
}

impl SpinLevel {
    /// The IPL a spin lock at this level raises to.
    #[inline(always)]
    pub const fn ipl(self) -> Ipl {
        match self {
            Self::Device => Ipl::Device,
            Self::Sched => Ipl::Sched,
            Self::High => Ipl::High,
        }
    }
}

/// The kernel's [`Env`](::sync::Env), which the lock aliases above are built
/// on. Code that takes a lock names those, never this.
pub struct KernelEnv;

// SAFETY: `enter` raises this CPU's IPL to at least `level`, which is above
// `Low`, so the thread can't be preempted and every interrupt handler that
// could take a lock at that level is held off. The IPL stays raised until the
// guard drops, which the default `exit` does once the lock is released, and
// the guard can't leave this thread, as it isn't Send.
unsafe impl ::sync::Env for KernelEnv {
    type Held = IplGuard;
    type Level = SpinLevel;

    #[inline(always)]
    fn enter(level: Self::Level) -> Self::Held {
        ipl::raise(level.ipl())
    }
}

#[cfg(ktest)]
mod tests {
    use super::*;
    use crate::kern::ktest::ktest;

    ktest! {
        fn spin_mutex_holds_its_level() {
            let mutex = SpinMutex::new(0, SpinLevel::Sched);
            {
                let mut value = mutex.lock();
                assert_eq!(ipl::current(), Ipl::Sched);
                *value += 1;
            }
            assert_eq!(ipl::current(), Ipl::Low);
            assert_eq!(*mutex.lock(), 1);
        }

        fn spin_mutex_never_lowers() {
            let _high = ipl::raise(Ipl::High);
            let mutex = SpinMutex::new((), SpinLevel::Device);
            {
                let _guard = mutex.lock();
                assert_eq!(ipl::current(), Ipl::High);
            }
            assert_eq!(ipl::current(), Ipl::High);
        }
    }
}
