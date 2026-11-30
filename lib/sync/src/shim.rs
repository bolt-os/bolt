// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! What loom has to see: the atomics, the cell the protected data lives in,
//! and the hint in spin loops.
//!
//! In the crate's own tests under `--cfg loom`, these are loom's, so it can
//! explore every interleaving of them; otherwise they're `core`'s, and the
//! cell and its pointers compile to plain pointers. Locks use only these,
//! never `core::sync::atomic` or `core::cell::UnsafeCell` directly.
//!
//! loom is a dev-dependency, so only the crate's unit tests can use it: a
//! build of the library itself, for doc-tests or another crate's tests, gets
//! `core`'s types even under `--cfg loom`.
//!
//! The cell's data is reached two ways, both as loom has them:
//!
//! - [`with`](UnsafeCell::with) and [`with_mut`](UnsafeCell::with_mut), for
//!   an access that ends with a closure;
//! - [`get`](UnsafeCell::get) and [`get_mut`](UnsafeCell::get_mut), which
//!   return a [`ConstPtr`] or [`MutPtr`] that counts as an access for as long
//!   as it lives. A guard holds one, so loom sees the data accessed for
//!   exactly as long as the lock is held. A raw pointer taken out of a
//!   closure would hide the access from loom instead.

#[cfg(all(loom, test))]
pub(crate) use loom::{
    cell::{ConstPtr, MutPtr, UnsafeCell},
    hint::spin_loop,
    sync::atomic,
};

#[cfg(not(all(loom, test)))]
pub(crate) use core::{hint::spin_loop, sync::atomic};

/// `core::cell::UnsafeCell` with loom's interface.
#[cfg(not(all(loom, test)))]
#[repr(transparent)]
pub(crate) struct UnsafeCell<T: ?Sized>(core::cell::UnsafeCell<T>);

#[cfg(not(all(loom, test)))]
impl<T> UnsafeCell<T> {
    /// `const`, unlike loom's: a lock built under loom can't be a static.
    pub(crate) const fn new(value: T) -> Self {
        Self(core::cell::UnsafeCell::new(value))
    }
}

#[cfg(not(all(loom, test)))]
impl<T: ?Sized> UnsafeCell<T> {
    /// Calls `f` with a pointer for reading the data.
    pub(crate) fn with<R>(&self, f: impl FnOnce(*const T) -> R) -> R {
        f(self.0.get())
    }

    /// Calls `f` with a pointer for writing the data.
    pub(crate) fn with_mut<R>(&self, f: impl FnOnce(*mut T) -> R) -> R {
        f(self.0.get())
    }

    /// A pointer for reading the data, for as long as it lives.
    pub(crate) fn get(&self) -> ConstPtr<T> {
        ConstPtr(self.0.get())
    }

    /// A pointer for writing the data, for as long as it lives.
    pub(crate) fn get_mut(&self) -> MutPtr<T> {
        MutPtr(self.0.get())
    }
}

/// `loom::cell::ConstPtr` without loom: a `*const T` from
/// [`UnsafeCell::get`].
#[cfg(not(all(loom, test)))]
pub(crate) struct ConstPtr<T: ?Sized>(*const T);

#[cfg(not(all(loom, test)))]
impl<T: ?Sized> ConstPtr<T> {
    /// The data, as a reference.
    ///
    /// # Safety
    ///
    /// As for dereferencing a `*const T`: nothing may write the data while
    /// the reference lives.
    pub(crate) unsafe fn deref(&self) -> &T {
        // SAFETY: The pointer came from a live `UnsafeCell`; the caller
        // ensures nothing writes the data meanwhile.
        unsafe { &*self.0 }
    }

    /// Calls `f` with the pointer.
    pub(crate) fn with<R>(&self, f: impl FnOnce(*const T) -> R) -> R {
        f(self.0)
    }
}

/// `loom::cell::MutPtr` without loom: a `*mut T` from
/// [`UnsafeCell::get_mut`].
#[cfg(not(all(loom, test)))]
pub(crate) struct MutPtr<T: ?Sized>(*mut T);

#[cfg(not(all(loom, test)))]
impl<T: ?Sized> MutPtr<T> {
    /// The data, as a mutable reference.
    ///
    /// # Safety
    ///
    /// As for dereferencing a `*mut T`: nothing else may reach the data while
    /// the reference lives.
    #[allow(clippy::mut_from_ref, reason = "mirrors loom's MutPtr::deref")]
    pub(crate) unsafe fn deref(&self) -> &mut T {
        // SAFETY: The pointer came from a live `UnsafeCell`; the caller
        // ensures nothing else reaches the data meanwhile.
        unsafe { &mut *self.0 }
    }

    /// Calls `f` with the pointer.
    pub(crate) fn with<R>(&self, f: impl FnOnce(*mut T) -> R) -> R {
        f(self.0)
    }
}

/// Helpers for host tests.
#[cfg(test)]
pub(crate) mod test {
    #[cfg(loom)]
    pub(crate) use loom::{sync::Arc, thread};
    #[cfg(not(loom))]
    pub(crate) use std::{sync::Arc, thread};

    /// Runs `f` under loom's model, once for every interleaving within its
    /// bounds, with `--cfg loom`; otherwise runs it once, as an ordinary test
    /// or under Miri.
    pub(crate) fn model(f: impl Fn() + Send + Sync + 'static) {
        #[cfg(loom)]
        loom::model(f);
        #[cfg(not(loom))]
        f();
    }
}

#[cfg(test)]
mod tests {
    use super::atomic::{AtomicBool, Ordering};
    use super::test::{Arc, model, thread};
    use super::{UnsafeCell, spin_loop};

    /// A value one thread writes and another reads, handed over with a
    /// release store and an acquire load.
    struct Shared {
        ready: AtomicBool,
        data: UnsafeCell<u32>,
    }

    // SAFETY: `data` is written before `ready` is set, and only read after
    // it's seen set.
    unsafe impl Sync for Shared {}

    impl Shared {
        fn new() -> Arc<Self> {
            Arc::new(Shared {
                ready: AtomicBool::new(false),
                data: UnsafeCell::new(0),
            })
        }

        fn wait(&self) {
            while !self.ready.load(Ordering::Acquire) {
                spin_loop();
            }
        }
    }

    /// The handover through `with_mut` and `with`: checks the shim's pieces
    /// are what each tool sees.
    #[test]
    fn publish_with_closures() {
        model(|| {
            let shared = Shared::new();
            let writer = {
                let shared = shared.clone();
                thread::spawn(move || {
                    // SAFETY: No one reads `data` until `ready` is set.
                    shared.data.with_mut(|p| unsafe { *p = 42 });
                    shared.ready.store(true, Ordering::Release);
                })
            };

            shared.wait();
            // SAFETY: `ready` was set after the last write to `data`.
            assert_eq!(shared.data.with(|p| unsafe { *p }), 42);
            writer.join().unwrap();
        });
    }

    /// The same handover through `get_mut` and `get`, as a guard holds them:
    /// the access lasts until the pointer drops.
    #[test]
    fn publish_with_pointers() {
        model(|| {
            let shared = Shared::new();
            let writer = {
                let shared = shared.clone();
                thread::spawn(move || {
                    {
                        let data = shared.data.get_mut();
                        // SAFETY: No one reads `data` until `ready` is set.
                        unsafe { *data.deref() = 42 };
                    }
                    shared.ready.store(true, Ordering::Release);
                })
            };

            shared.wait();
            {
                let data = shared.data.get();
                // SAFETY: `ready` was set after the writer's pointer dropped.
                assert_eq!(unsafe { *data.deref() }, 42);
            }
            writer.join().unwrap();
        });
    }
}
