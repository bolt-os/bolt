// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Mutexes: data reached only by whoever holds the lock around it.
//!
//! [`Mutex`] is the data and its lock; the lock is any [`RawLock`], so one
//! `Mutex` serves every kind of lock. The locks themselves are in submodules:
//! [`spin`] for now.

pub mod spin;

use core::{
    fmt,
    mem::ManuallyDrop,
    ops::{Deref, DerefMut},
};

use crate::{
    Env,
    mutex::spin::SpinLock,
    shim::{MutPtr, UnsafeCell},
};

/// A lock without data: what [`Mutex`] is built on.
///
/// Taking it returns a [`Held`](RawLock::Held), which [`unlock`](RawLock::unlock)
/// takes back. What it carries depends on the lock: for a spin lock in the
/// kernel, the IPL guard that restores the level the lock raised.
///
/// # Safety
///
/// [`Mutex`] hands out `&mut T` on the strength of this, so an
/// implementation must ensure:
///
/// - [`lock`](RawLock::lock), and [`try_lock`](RawLock::try_lock) when it
///   returns `Some`, return only when no one else holds the lock, and the
///   lock is then held until it's unlocked;
/// - taking the lock synchronizes with the `unlock` that last released it,
///   as an acquire load does with a release store, so the holder sees every
///   write made under the lock before;
/// - [`unlock`](RawLock::unlock) is done with `held`, by dropping it or by
///   giving it to [`Env::exit`], only after the lock is released, since that
///   may let in what the lock kept out, like an interrupt that takes the
///   same lock.
pub unsafe trait RawLock {
    /// Kept while the lock is held, and given back to
    /// [`unlock`](RawLock::unlock). Nothing else may drop it, since it may be
    /// a `Held` of an [`Env`] that mustn't be dropped.
    type Held;

    /// Takes the lock if no one holds it, without waiting.
    fn try_lock(&self) -> Option<Self::Held>;

    /// Takes the lock, waiting for as long as someone else holds it.
    fn lock(&self) -> Self::Held;

    /// Releases the lock.
    ///
    /// # Safety
    ///
    /// The caller holds the lock, and `held` came from the
    /// [`lock`](RawLock::lock) or [`try_lock`](RawLock::try_lock) that took
    /// it.
    unsafe fn unlock(&self, held: Self::Held);
}

/// Data of type `T` and the [`RawLock`] `L` around it: the data is reached
/// only through the [`MutexGuard`] that taking the lock returns, so only by
/// one holder at a time.
///
/// For a spin lock it's [`Mutex<T, SpinLock<E>>`], built with
/// [`new`](Mutex::new); the kernel names its mutexes with type aliases, so it
/// never spells out the lock. Any other lock goes in with
/// [`from_raw`](Mutex::from_raw).
pub struct Mutex<T: ?Sized, L: RawLock> {
    lock: L,
    /// Reached only through a guard, or through `&mut self` or `self`, when no
    /// guard can be alive.
    data: UnsafeCell<T>,
}

/// # Safety
///
/// Moving a `Mutex` moves its data, so the data must be `Send`; the lock is
/// moved too.
// SAFETY: See `# Safety` above.
unsafe impl<T: ?Sized + Send, L: RawLock + Send> Send for Mutex<T, L> {}

/// # Safety
///
/// A shared `Mutex` lets each thread that takes its lock reach the data, one
/// at a time: the data is handed between threads, so it must be `Send`, but
/// it's never shared between them, so it needn't be `Sync`. The lock is
/// shared, so it must be `Sync`.
// SAFETY: See `# Safety` above.
unsafe impl<T: ?Sized + Send, L: RawLock + Sync> Sync for Mutex<T, L> {}

impl<T, L: RawLock> Mutex<T, L> {
    /// A mutex around `value`, using `lock`, which must be free.
    ///
    /// Not `const` under loom, whose cells can't be built in a `const fn`.
    #[cfg(all(loom, test))]
    pub fn from_raw(lock: L, value: T) -> Mutex<T, L> {
        Self {
            lock,
            data: UnsafeCell::new(value),
        }
    }

    /// A mutex around `value`, using `lock`, which must be free. `const`, so
    /// a mutex can be a static.
    #[cfg(not(all(loom, test)))]
    pub const fn from_raw(lock: L, value: T) -> Mutex<T, L> {
        Self {
            lock,
            data: UnsafeCell::new(value),
        }
    }

    /// The data, taking the mutex apart. No lock is needed: owning the mutex
    /// means no one else can reach it.
    pub fn into_inner(self) -> T {
        self.data.into_inner()
    }
}

impl<T, E: Env> Mutex<T, SpinLock<E>> {
    /// A mutex around `value`, using a spin lock taken at `level`.
    ///
    /// Not `const` under loom, whose atomics and cells can't be built in a
    /// `const fn`.
    #[cfg(all(loom, test))]
    pub fn new(value: T, level: E::Level) -> Self {
        Self::from_raw(SpinLock::new(level), value)
    }

    /// A mutex around `value`, using a spin lock taken at `level`. `const`,
    /// so a mutex can be a static.
    #[cfg(not(all(loom, test)))]
    pub const fn new(value: T, level: E::Level) -> Self {
        Self::from_raw(SpinLock::new(level), value)
    }
}

impl<T: ?Sized, L: RawLock> Mutex<T, L> {
    /// The guard for a lock just taken.
    ///
    /// # Safety
    ///
    /// The caller has just taken the lock, and `held` is what taking it
    /// returned.
    unsafe fn guard(&self, held: L::Held) -> MutexGuard<'_, T, L> {
        MutexGuard {
            lock: &self.lock,
            data: ManuallyDrop::new(self.data.get_mut()),
            held: ManuallyDrop::new(held),
        }
    }

    /// Takes the lock, waiting for as long as someone else holds it, and
    /// returns a guard to reach the data through. The lock is released when
    /// the guard drops.
    ///
    /// Taking a lock this thread already holds never returns: a spin lock
    /// spins forever.
    pub fn lock(&self) -> MutexGuard<'_, T, L> {
        let held = self.lock.lock();
        // SAFETY: The lock was taken just above, and returned `held`.
        unsafe { self.guard(held) }
    }

    /// Takes the lock if no one holds it, without waiting, and returns a
    /// guard to reach the data through.
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T, L>> {
        self.lock.try_lock().map(|held| {
            // SAFETY: The lock was taken just above, and returned `held`.
            unsafe { self.guard(held) }
        })
    }

    /// The data, without taking the lock: `&mut self` means no one else can
    /// reach the mutex, so no guard is alive.
    pub fn get_mut(&mut self) -> &mut T {
        // SAFETY: Nothing else reaches the data while `self` is borrowed
        // mutably, and the reference borrows it.
        self.data.with_mut(|p| unsafe { &mut *p })
    }
}

/// Shows the data if the lock is free, and `<locked>` if not. It never waits
/// for the lock: debug output of a held mutex, as in a panic message, would
/// otherwise never finish.
impl<T: ?Sized + fmt::Debug, L: RawLock> fmt::Debug for Mutex<T, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("Mutex");
        match self.try_lock() {
            Some(guard) => d.field("data", &&*guard),
            None => d.field("data", &format_args!("<locked>")),
        };
        d.finish_non_exhaustive()
    }
}

/// A [`Mutex`]'s lock, held: the data is reached through it, by
/// [`Deref`] and [`DerefMut`], and the lock is released when it drops.
///
/// It isn't `Send`: a lock's `Held` may belong to the thread that took it,
/// like the kernel's IPL guard, which belongs to its CPU.
#[must_use = "the lock is released when the guard drops"]
pub struct MutexGuard<'a, T: ?Sized, L: RawLock> {
    lock: &'a L,
    /// The data, accessed for as long as the guard lives, as loom sees it.
    /// Dropped before the lock is released, or loom would see the access
    /// outlive the lock.
    data: ManuallyDrop<MutPtr<T>>,
    /// What taking the lock returned, given back to unlock it.
    held: ManuallyDrop<L::Held>,
}

/// # Safety
///
/// A shared guard only gives out `&T`, so the data must be `Sync`; its lock
/// and `Held` are shared too.
// SAFETY: See `# Safety` above.
unsafe impl<T: ?Sized + Sync, L: RawLock + Sync> Sync for MutexGuard<'_, T, L> where L::Held: Sync {}

impl<T: ?Sized, L: RawLock> Deref for MutexGuard<'_, T, L> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        // SAFETY: The guard holds the lock, and the reference borrows the
        // guard, so nothing writes the data while it lives. Through `with`,
        // so it's a shared reference: shared borrows of the guard can
        // overlap, and two `&mut T` mustn't.
        self.data.with(|p| unsafe { &*p })
    }
}

impl<T: ?Sized, L: RawLock> DerefMut for MutexGuard<'_, T, L> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: The guard holds the lock, and the reference borrows the
        // guard mutably, so nothing else reaches the data while it lives.
        self.data.with(|p| unsafe { &mut *p })
    }
}

impl<T: ?Sized + fmt::Debug, L: RawLock> fmt::Debug for MutexGuard<'_, T, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: ?Sized + fmt::Display, L: RawLock> fmt::Display for MutexGuard<'_, T, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

/// Releases the lock.
impl<T: ?Sized, L: RawLock> Drop for MutexGuard<'_, T, L> {
    fn drop(&mut self) {
        // SAFETY: Neither field is used again: the guard is being dropped.
        // The pointer goes first, so the access ends before the lock is
        // released.
        let held = unsafe {
            ManuallyDrop::drop(&mut self.data);
            ManuallyDrop::take(&mut self.held)
        };
        // SAFETY: The guard holds the lock, and `held` is what taking it
        // returned (see `Mutex::guard`).
        unsafe { self.lock.unlock(held) };
    }
}

#[cfg(test)]
mod tests {
    use super::{Mutex, SpinLock};
    use crate::env::TestEnv;
    use crate::shim::test::{Arc, model, thread};

    type TestMutex<T> = Mutex<T, SpinLock<TestEnv>>;

    /// Two threads increment a plain counter through the guard. Under loom,
    /// it fails if the guard's access can overlap another holder's, or
    /// outlast the lock.
    #[test]
    fn mutual_exclusion() {
        model(|| {
            let mutex = Arc::new(TestMutex::new(0u32, ()));
            let other = {
                let mutex = mutex.clone();
                thread::spawn(move || *mutex.lock() += 1)
            };
            *mutex.lock() += 1;
            other.join().unwrap();
            assert_eq!(*mutex.lock(), 2);
        });
    }

    #[test]
    fn try_lock_fails_while_guarded() {
        model(|| {
            let mutex = TestMutex::new(7u32, ());
            let guard = mutex.lock();
            assert!(mutex.try_lock().is_none());
            drop(guard);
            assert_eq!(*mutex.try_lock().expect("the guard dropped"), 7);
        });
    }

    /// Two shared borrows of one guard at once. Under Miri, it fails if
    /// `Deref` makes a `&mut T` for each.
    #[test]
    fn overlapping_shared_borrows() {
        model(|| {
            let mutex = TestMutex::new(7u32, ());
            let guard = mutex.lock();
            let (a, b) = (&*guard, &*guard);
            assert_eq!(*a + *b, 14);
        });
    }

    #[test]
    fn get_mut_and_into_inner() {
        model(|| {
            let mut mutex = TestMutex::new(1u32, ());
            *mutex.get_mut() += 1;
            assert_eq!(mutex.into_inner(), 2);
        });
    }

    #[test]
    fn debug_never_waits() {
        model(|| {
            let mutex = TestMutex::new(7u32, ());
            assert_eq!(format!("{mutex:?}"), "Mutex { data: 7, .. }");
            let guard = mutex.lock();
            assert_eq!(format!("{mutex:?}"), "Mutex { data: <locked>, .. }");
            assert_eq!(format!("{guard:?} {guard}"), "7 7");
        });
    }
}
