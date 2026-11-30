// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Spin locks: a lock whose waiters spin until it's free, rather than
//! blocking.

use crate::{
    Env,
    mutex::RawLock,
    shim::{
        atomic::{AtomicU32, Ordering},
        spin_loop,
    },
};

/// A lock whose waiters spin, taken at a level of its [`Env`]: in the
/// kernel, an IPL.
///
/// Taking it enters the level first, then spins, so the level stays entered
/// while the CPU waits as well as while it holds the lock. That way nothing
/// running at or below the level, like an interrupt handler that takes the
/// same lock, can get in between taking the lock and entering the level,
/// and spin on this CPU's own lock forever.
///
/// It's held for short stretches with the level entered, so a holder must
/// never block or sleep.
///
/// Waiters spin on a plain load, and only try to take the lock once it
/// looks free, so they don't keep taking its cache line from the holder. It
/// isn't fair: under contention, a waiter can lose to others indefinitely.
///
/// Its methods are also [`RawLock`]'s, so a direct user doesn't need that
/// trait in scope. [`Mutex`](crate::mutex::Mutex) uses it for the data it
/// protects.
pub struct SpinLock<E: Env> {
    /// The level taking the lock enters.
    level: E::Level,
    /// [`FREE`](Self::FREE) or [`HELD`](Self::HELD).
    lock: AtomicU32,
}

impl<E: Env> SpinLock<E> {
    /// No one holds the lock.
    const FREE: u32 = 0;
    /// Someone holds the lock.
    const HELD: u32 = 1;

    /// A free lock, taken at `level`.
    ///
    /// Not `const` under loom, whose atomics can't be built in a `const fn`.
    #[cfg(all(loom, test))]
    pub fn new(level: E::Level) -> SpinLock<E> {
        Self {
            level,
            lock: AtomicU32::new(Self::FREE),
        }
    }

    /// A free lock, taken at `level`. `const`, so a lock can be a static.
    #[cfg(not(all(loom, test)))]
    pub const fn new(level: E::Level) -> SpinLock<E> {
        Self {
            level,
            lock: AtomicU32::new(Self::FREE),
        }
    }

    /// Whether someone holds the lock, for assertions: not who, and only as
    /// of the moment it looked, so it's no reason to expect a
    /// [`try_lock`](Self::try_lock) to succeed.
    pub fn is_locked(&self) -> bool {
        self.lock.load(Ordering::Relaxed) == Self::HELD
    }

    /// Takes the lock if no one holds it, without waiting.
    ///
    /// The level is entered either way. If the lock was taken, it's left by
    /// [`unlock`](Self::unlock), given the returned `Held`; if not, it's left
    /// again before this returns.
    pub fn try_lock(&self) -> Option<E::Held> {
        let held = E::enter(self.level);

        // Not `compare_exchange_weak`: it can fail when the lock is free,
        // and the caller would take that for the lock being held.
        if self
            .lock
            .compare_exchange(Self::FREE, Self::HELD, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            Some(held)
        } else {
            E::exit(held);
            None
        }
    }

    /// Takes the lock, spinning for as long as someone else holds it.
    ///
    /// The returned `Held` keeps the lock's level entered; give it back to
    /// [`unlock`](Self::unlock).
    pub fn lock(&self) -> E::Held {
        let held = E::enter(self.level);

        // A failed attempt waits on a plain load until the lock looks free
        // before trying again.
        while self
            .lock
            .compare_exchange_weak(Self::FREE, Self::HELD, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            while self.lock.load(Ordering::Relaxed) != Self::FREE {
                spin_loop();
            }
        }

        held
    }

    /// Releases the lock, then leaves its level by giving `held` to
    /// [`Env::exit`].
    ///
    /// The lock is released first: leaving the level first would let in
    /// something that takes the lock, like an interrupt handler, which would
    /// spin on this CPU's own lock forever.
    ///
    /// With debug assertions on, unlocking a free lock panics.
    ///
    /// # Safety
    ///
    /// The caller holds the lock, and `held` came from the
    /// [`lock`](Self::lock) or [`try_lock`](Self::try_lock) that took it.
    /// Unlocking a lock someone else holds would let a second holder in
    /// alongside them.
    pub unsafe fn unlock(&self, held: E::Held) {
        if cfg!(debug_assertions) {
            // Check that the lock was actually held.
            let prev = self.lock.swap(Self::FREE, Ordering::Release);
            debug_assert_eq!(prev, Self::HELD, "unlocked a free spin lock");
        } else {
            self.lock.store(Self::FREE, Ordering::Release);
        }
        E::exit(held);
    }
}

/// Forwards to the inherent methods, [`SpinLock::try_lock`],
/// [`SpinLock::lock`] and [`SpinLock::unlock`], which a direct user of a
/// `SpinLock` calls without this trait in scope.
///
/// # Safety
///
/// - Only one thread at a time can compare-exchange the lock from free to
///   held, and only `unlock` sets it back.
/// - The compare-exchange is `Acquire` and the store releasing the lock
///   `Release`, so a holder sees every write made by the holders before it.
/// - `unlock` gives `held` to `Env::exit` only after that store.
// SAFETY: `clippy` does not recognize the `# Safety` section above.
unsafe impl<E: Env> RawLock for SpinLock<E> {
    type Held = E::Held;

    #[inline(always)]
    fn try_lock(&self) -> Option<Self::Held> {
        self.try_lock()
    }

    #[inline(always)]
    fn lock(&self) -> Self::Held {
        self.lock()
    }

    #[inline(always)]
    unsafe fn unlock(&self, held: Self::Held) {
        // SAFETY: The caller meets `RawLock::unlock`'s contract, which is
        // `SpinLock::unlock`'s.
        unsafe { self.unlock(held) };
    }
}

#[cfg(test)]
#[allow(
    clippy::let_unit_value,
    reason = "TestEnv's Held is (), but the tests keep it as any Held is kept"
)]
mod tests {
    use super::SpinLock;
    use crate::env::TestEnv;
    use crate::shim::UnsafeCell;
    use crate::shim::test::{Arc, model, thread};

    /// A counter that only the lock's holder touches.
    struct Counter {
        lock: SpinLock<TestEnv>,
        count: UnsafeCell<u32>,
    }

    // SAFETY: `count` is only reached with `lock` held.
    unsafe impl Sync for Counter {}

    impl Counter {
        fn increment(&self) {
            let held = self.lock.lock();
            // SAFETY: The lock is held.
            self.count.with_mut(|p| unsafe { *p += 1 });
            // SAFETY: Taken just above, by this thread.
            unsafe { self.lock.unlock(held) };
        }
    }

    /// Two threads increment a counter under the lock. Under loom, it fails
    /// if they can ever hold it at once, or if one can miss the other's
    /// write: the increments are a load and a store, not an atomic.
    #[test]
    fn mutual_exclusion() {
        model(|| {
            let counter = Arc::new(Counter {
                lock: SpinLock::new(()),
                count: UnsafeCell::new(0),
            });
            let other = {
                let counter = counter.clone();
                thread::spawn(move || counter.increment())
            };
            counter.increment();
            other.join().unwrap();

            let held = counter.lock.lock();
            // SAFETY: The lock is held.
            assert_eq!(counter.count.with(|p| unsafe { *p }), 2);
            // SAFETY: Taken just above.
            unsafe { counter.lock.unlock(held) };
        });
    }

    #[test]
    fn try_lock_fails_while_held() {
        model(|| {
            let lock = SpinLock::<TestEnv>::new(());
            let held = lock.lock();
            assert!(lock.is_locked());
            assert!(lock.try_lock().is_none());

            // SAFETY: Taken just above.
            unsafe { lock.unlock(held) };
            assert!(!lock.is_locked());
            let held = lock.try_lock().expect("the lock is free");
            // SAFETY: Taken just above.
            unsafe { lock.unlock(held) };
        });
    }

    /// Without loom, whose runs are built with `--release`, so without
    /// debug assertions.
    #[cfg(all(debug_assertions, not(loom)))]
    #[test]
    #[should_panic = "unlocked a free spin lock"]
    fn unlocking_a_free_lock_panics() {
        let lock = SpinLock::<TestEnv>::new(());
        // SAFETY: Not met, which is what's tested: `TestEnv::Held` is `()`,
        // so nothing but the lock's state is wrong afterwards.
        unsafe { lock.unlock(()) };
    }

    /// Checks when the lock enters and leaves its level, with an `Env` that
    /// tracks the level per thread, and whose `Held` panics if it's dropped
    /// rather than given to `exit`. Without loom: the tracking is a
    /// thread-local, which loom's threads don't have.
    #[cfg(not(loom))]
    mod level {
        use core::cell::Cell;
        use core::{mem, ptr};

        use super::SpinLock;
        use crate::Env;

        thread_local! {
            /// How many times this thread has entered the level and not
            /// left it.
            static ENTERED: Cell<u32> = const { Cell::new(0) };
            /// A lock that must be free whenever the level is left for the
            /// last time.
            static WATCHED: Cell<*const SpinLock<TrackingEnv>> =
                const { Cell::new(ptr::null()) };
        }

        struct TrackingEnv;

        /// Only `exit` may take it apart.
        struct Held;

        impl Drop for Held {
            fn drop(&mut self) {
                panic!("dropped a Held instead of giving it to exit");
            }
        }

        // SAFETY: Host threads aren't interrupted to run other code, so the
        // level holds nothing off; see `TestEnv`.
        unsafe impl Env for TrackingEnv {
            type Level = ();
            type Held = Held;

            fn enter(_level: ()) -> Held {
                ENTERED.set(ENTERED.get() + 1);
                Held
            }

            fn exit(held: Held) {
                // Only leaving the outermost entry: a failed `try_lock`
                // nested in the holder's entry leaves while the lock is held,
                // as it should.
                let watched = WATCHED.get();
                if !watched.is_null() && ENTERED.get() == 1 {
                    // SAFETY: `watch` sets it to a lock that outlives the
                    // test, and clears it before the lock goes away.
                    let watched = unsafe { &*watched };
                    assert!(!watched.is_locked(), "left the level before unlocking");
                }
                ENTERED.set(ENTERED.get() - 1);
                mem::forget(held);
            }
        }

        /// Runs `f` with `lock` watched by `exit`.
        fn watch(lock: &SpinLock<TrackingEnv>, f: impl FnOnce()) {
            WATCHED.set(lock);
            f();
            WATCHED.set(ptr::null());
        }

        #[test]
        fn entered_while_held() {
            let lock = SpinLock::<TrackingEnv>::new(());
            watch(&lock, || {
                let held = lock.lock();
                assert_eq!(ENTERED.get(), 1);
                // SAFETY: Taken just above.
                unsafe { lock.unlock(held) };
                assert_eq!(ENTERED.get(), 0);
            });
        }

        #[test]
        fn left_after_failed_try_lock() {
            let lock = SpinLock::<TrackingEnv>::new(());
            let held = lock.lock();
            assert!(lock.try_lock().is_none());
            assert_eq!(ENTERED.get(), 1, "a failed try_lock stayed in the level");
            // SAFETY: Taken just above.
            unsafe { lock.unlock(held) };
            assert_eq!(ENTERED.get(), 0);
        }

        /// A `Mutex`'s guard gives its `Held` back through `unlock`, after
        /// releasing the lock, and never drops it.
        #[test]
        fn mutex_guard_exits() {
            let mutex = crate::mutex::Mutex::<u32, SpinLock<TrackingEnv>>::new(1, ());
            watch(&mutex.lock, || {
                let mut guard = mutex.lock();
                *guard += 1;
                assert!(mutex.try_lock().is_none());
                assert_eq!(ENTERED.get(), 1);
                drop(guard);
                assert_eq!(ENTERED.get(), 0);
            });
            assert_eq!(mutex.into_inner(), 2);
        }
    }
}
